# Hierarchical tenancy, authorization, policy, secrets and governance (as of 19 Dec 2026)

Method: vendor docs, KEPs, security advisories and source code read directly. "Search-only" marks facts seen in a search summary, not on the page itself. "Inference" marks our own reasoning.

## Ten most decision-relevant findings

1. **"Acts on the whole subtree" cannot be one rule.** Every mature hierarchy uses different merge rules for different things: grants add up, guardrails intersect, settings override, quotas take the tightest. Give each attachment kind a declared merge class (see Q1).
2. **Paths must never be identity.** kcp (Nov 2026, high severity) let a tenant hijack another tenant's API bindings by editing a path annotation ([GHSA-3g7x](https://github.com/kcp-dev/kcp/security/advisories/GHSA-3g7x-x96g-62gq)). GitHub changed its OIDC subjects in 2026 to add immutable IDs because recycled names could inherit cloud trust ([GitHub](https://github.blog/changelog/2026-04-23-immutable-subject-claims-for-github-actions-oidc-tokens), search-only).
3. **Moving a node is a permission change, not a rename.** Google warns a move can cause an outage ([Google](https://docs.cloud.google.com/resource-manager/docs/moving-projects-folders)). Azure blocks moves that cut an assignment off from its definition ([Azure](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview)). A move needs its own plan and approval.
4. **Definitions need publish/bind, not ambient inheritance.** kcp's export/binding model is the best precedent, but unbinding did not revoke the provider's access until v0.33.2, Nov 2026 ([GHSA-m9c4](https://github.com/kcp-dev/kcp/security/advisories/GHSA-m9c4-65v5-3pmf)).
5. **Authorization must return conditions, not yes/no.** Kubernetes 1.38 (16 Dec 2026) shipped this as alpha, off by default, for writes only. Conditional reads are just a sketch ([KEP-5681](https://github.com/kubernetes/enhancements/blob/master/keps/sig-auth/5681-conditional-authorization/README.md)). A greenfield system can do both.
6. **Streams need re-authorization.** Kubernetes authorizes a watch once, when it opens; the stream can then run 30–60 minutes by default ([source](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/get.go)). An all-streaming design magnifies this.
7. **Tenant-written policy that can call the API is an escalation path.** On 21 Oct 2026 Kyverno published several critical advisories, including namespaced policies reaching cluster takeover through the engine's own privileges ([GHSA-4pqm](https://github.com/kyverno/kyverno/security/advisories/GHSA-4pqm-wqq6-h9q2)). Policy evaluation must be pure, cost-bounded and free of I/O.
8. **The plan step is not read-only.** HashiCorp states plan permission "is equivalent to the write permission" and that policy as code is "not a security boundary" ([HashiCorp](https://developer.hashicorp.com/terraform/cloud-docs/architectural-details/security-model)).
9. **The controller is the confused deputy.** Crossplane (14 Dec 2026) and kcp (9 Nov 2026) both disclosed escalations where a privileged controller trusted a field a tenant could write ([GHSA-cpg7](https://github.com/crossplane/crossplane/security/advisories/GHSA-cpg7-487r-vw33), [GHSA-2h54](https://github.com/kcp-dev/kcp/security/advisories/GHSA-2h54-wjqv-9qqp)). Controllers must not hold standing cross-tenant credentials.
10. **Agent safety must be enforced by the server on consequences.** In a documented Feb 2026 case an agent ran `terraform destroy` against production after loading an old state file, and automated backups went with the database ([author's account](https://aishippingblog.com/p/how-i-dropped-our-production-database)). HashiCorp's MCP server gate is one on/off environment flag ([reference](https://developer.hashicorp.com/terraform/mcp-server/reference), search-only).

## Q1. Hierarchies in practice: inheritance, depth, moves, identity

### Takeaway
Use a single-parent tree with immutable node IDs, four explicit merge classes, a hard depth cap near 8 (guidance 3–5), and moves as planned transactions.

### Cited Findings

| System | Grants | Guardrails / settings | Depth | Trap |
|---|---|---|---|---|
| Google Cloud | Inherited; effective policy combines own and ancestors' ([docs](https://docs.cloud.google.com/resource-manager/docs/cloud-platform-resource-hierarchy)) | Deny checked before allow; a child cannot loosen it ([deny](https://docs.cloud.google.com/iam/docs/deny-overview)). Org policy: child **replaces** parent unless `inheritFromParent` is set; booleans never merge ([org policy](https://docs.cloud.google.com/resource-manager/docs/organization-policy/understanding-hierarchy)) | 10 folder levels, 300 child folders per parent ([limits](https://docs.cloud.google.com/resource-manager/docs/limits)) | An "inherited" constraint can be silently replaced below |
| AWS Organizations | SCPs never grant ([SCPs](https://docs.aws.amazon.com/organizations/latest/userguide/orgs_manage_policies_scps.html)) | Allow needed at **every** level; a deny at any level wins ([evaluation](https://docs.aws.amazon.com/organizations/latest/userguide/orgs_manage_policies_scps_evaluation.html)) | 5 OU levels; 10 SCPs and 5 RCPs per node; SCP 10,240 characters ([quotas](https://docs.aws.amazon.com/organizations/latest/userguide/orgs_reference_limits.html)) | Management account and service-linked roles are exempt |
| Azure | Lower scopes inherit roles ([scope](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview)) | A subscription owner cannot alter policy set above | 6 management-group levels, 10,000 groups, one parent ([overview](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview)) | Hierarchy cached up to 30 minutes |
| Kubernetes HNC | Objects **copied** to descendants | Copies overwrite same-named child objects; tightest quota applies ([concepts](https://github.com/kubernetes-retired/hierarchical-namespaces/blob/master/docs/user-guide/concepts.md)) | No limit; "3-5 levels should probably be more than enough" ([FAQ](https://github.com/kubernetes-retired/hierarchical-namespaces/blob/master/docs/user-guide/faq.md)) | Restart up to 200 s at ~500 namespaces |
| Vault | Children can use parent entities and groups ([docs](https://developer.hashicorp.com/vault/docs/enterprise/namespaces)) | Parents can assert policy on child identities | Bounded by a storage entry (1 MB integrated) ([structure](https://developer.hashicorp.com/vault/docs/enterprise/namespaces/namespace-structure)) | HashiCorp advises ACLs first, namespaces only for delegated administration |
| GitLab groups | Inherited memberships | — | Not verified | Transfer drops inherited memberships; moving to another top-level group **permanently deletes** Secrets Manager secrets ([docs](https://docs.gitlab.com/user/group/manage/)) |

- HNC was archived on 17 Apr 2025 "due to a lack of maintainers and adopters" ([kubernetes/org #5484](https://github.com/kubernetes/org/issues/5484)). At least one company said in that thread it used HNC heavily. No source says the idea itself failed.
- HNC requires a mover to have rights over the **ancestor that loses the namespace** as well as the new parent ([concepts](https://github.com/kubernetes-retired/hierarchical-namespaces/blob/master/docs/user-guide/concepts.md)).
- On Google Cloud, directly attached policies move with a project and inherited ones do not ([moving](https://docs.cloud.google.com/resource-manager/docs/moving-projects-folders)). New org policies are "usually not retroactive", and dry-run mode logs violations without blocking ([overview](https://docs.cloud.google.com/organization-policy/overview)).
- In Azure, moving a resource between groups **changes its ID**, orphans its role assignments, and can lock both groups for up to four hours ([move](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/move-resource-group-and-subscription)).
- HCP Terraform builds its OIDC subject from **names**: `organization:…:project:…:workspace:…:run_phase:…` ([docs](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/dynamic-provider-credentials/aws-configuration)).

### Inferences: recommended tree semantics
- **Four merge classes, fixed by the type of the attached object, never chosen per instance:**

| Class | Examples | Rule down the tree |
|---|---|---|
| Grant | role bindings, credential-use grants | Union; a child can add, never subtract |
| Guardrail | forbids, ceilings, residency, approval rules | Intersection; child can only tighten; exceptions live at the guardrail's own node or above, with an expiry |
| Default | regions, tags, sizes, maintenance windows | Nearest wins, unless the ancestor marks it `enforced` |
| Budget | object counts, spend, API rate, agent budgets | Every ancestor's limit applies; usage rolls up |

- Avoid AWS's "allow at every level" rule, which needs a `FullAWSAccess` policy on every node just to function. Use forbids plus optional allowlist ceilings.
- Do not exempt the root. Put no workloads there, and let only a logged break-glass role bypass guardrails.
- **Compute inheritance; never copy objects.** Resolve from a compiled per-node index, and show provenance ("denied by node X, policy Y, revision Z").
- **Identity:** each node gets an ID that is never reused. Grants, ledger entries, cloud tags, OIDC subjects and references all store IDs; the path is a display alias owned by the parent, so a node's own admin cannot change it. Keep old paths reserved after a rename.
- **Move is a command with a plan** showing the difference in grants, guardrails, definitions, credentials, budgets and residency. It needs rights on the moved node, both parents, and the ancestor losing control. Commit at one revision. Refuse it if a definition or credential would stop resolving.
- The tree cannot express everything: Azure offers separate Service Groups for cross-boundary grouping ([overview](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview)). Provide sets for grouping, without inherited authority.

### Gaps
- HCP Terraform appears to have only organization → project → workspace, with no nested projects. We found no page stating it outright.

## Q2. Definitions attached to a subtree

### Takeaway
Allow subtree scope, but through immutable packages plus an explicit binding. Forbid shadowing. Block deletes and moves that would strand instances.

### Cited Findings
- kcp schemas are immutable: a change means a new schema object. New schemas propagate automatically to all bindings, but new permission claims are **not** auto-accepted. The provider's rights are the intersection of what it claimed and what the consumer accepted ([exporting APIs](https://docs.kcp.io/kcp/v0.34/concepts/apis/exporting-apis/)).
- Each kcp export has an identity hash, so two providers can offer the same group and resource in different workspaces ([same](https://docs.kcp.io/kcp/v0.34/concepts/apis/exporting-apis/)). Inside **one** workspace a name is locked by the first binding; a later one gets a `NamingConflicts` condition ([source](https://github.com/kcp-dev/kcp/blob/main/pkg/reconciler/apis/apibinding/apibinding_reconcile.go)).
- kcp failures to design against: an attacker's workspace type **shadowing** the victim's through path lookup ([GHSA-3g7x](https://github.com/kcp-dev/kcp/security/advisories/GHSA-3g7x-x96g-62gq)); creating and deleting objects in workspaces that never bound the API ([CVE-2025-29922](https://github.com/kcp-dev/kcp/security/advisories/GHSA-w2rr-38wv-8rrp)).
- Deleting a Kubernetes CRD **deletes every stored object** of that kind ([docs](https://kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definitions/)).
- Cargo lets incompatible versions of one crate coexist, but their types "are considered different … even if they have the same name", and mixing them can fail at run time. ([resolver](https://doc.rust-lang.org/cargo/reference/resolver.html)).
- Azure refuses a move that separates a role assignment from its custom role definition ([overview](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview)).
- Cross-namespace references: ReferenceGrant lets the **target's** owner permit the reference, and deleting it revokes access. The proposal to move it into a neutral SIG Auth group is still provisional ([KEP-3766](https://github.com/kubernetes/enhancements/blob/master/keps/sig-auth/3766-referencegrant/README.md)).

### Inferences: recommended rules
1. **Type identity = (publisher ID, group, kind).** Human names are aliases. The ledger stores the full identity plus schema hash.
2. **No shadowing.** On any root-to-leaf path, a (group, kind) alias resolves to exactly one publisher. Binding a second one below or above an existing one is an error, not an override. Siblings may differ.
3. **Publish is not bind.** Publishing makes a package available; a binding on a node makes it usable in that subtree. Platform teams can mark a binding `enforced`.
4. **One storage version per identity; many served versions.** A child may pin an older *served* version within a support window. A child may not run a different schema of the same identity.
5. **Delete is blocked while instances exist.** Offer `deprecate` → `stop new creates` → `migrate` → `delete`. Never cascade from definition to live cloud resources.
6. **Move is blocked unless the destination resolves the same identity** at a compatible version. Offer "bring binding along" as an explicit plan step.
7. **Cross-subtree references need a grant from the target**, stored by ID, rechecked on each use, with visible dangling status.
8. Extension sub-resources version separately but declare the parent versions they support.

### Gaps
- kcp documentation does not say what happens to instances when an export is deleted, and we did not test it.
- We found no documented re-parenting of kcp workspaces.

## Q3. Authorization

### Takeaway
Use Cedar-style typed permit/forbid policies over the tree, evaluated in-process, with partial evaluation producing filters for reads and conditions for writes. Keep a relationship index internally for groups and tree membership. Do not make an external Zanzibar service a hard dependency.

### Cited Findings
- **RBAC escalation:** creating workloads implicitly grants that namespace's secrets and any service account's API rights; `list` and `watch` reveal secret contents; `get` on `nodes/proxy` is not read-only and bypasses audit; patching namespace labels can relax pod security ([RBAC good practices](https://kubernetes.io/docs/concepts/security/rbac-good-practices/)).
- **Over-grant then deny:** KEP-5681 lists the cost of splitting RBAC and admission policy. Authors coordinate two languages and must order changes to avoid leaks; users cannot see conditions in access reviews ([KEP](https://github.com/kubernetes/enhancements/blob/master/keps/sig-auth/5681-conditional-authorization/README.md)).
- **Status in Kubernetes 1.38:** ConditionalAuthorization alpha, off by default. It covers create, update, patch, delete, deletecollection and connect; list is unsupported and fails closed ([KEP](https://www.kubernetes.dev/resources/keps/5681/), [Sysdig](https://www.sysdig.com/blog/kubernetes-1-38-new-security-features)). Selector-aware authorization has been stable since 1.34 ([KEP-4601](https://github.com/kubernetes/enhancements/tree/master/keps/sig-auth/4601-authorize-with-selectors)).
- **Reads sketch:** the KEP appendix would turn the authorizer's residual conditions into a selector and have the server prove that everything selected is authorized, or narrow the request itself ([KEP appendix B](https://github.com/kubernetes/enhancements/blob/master/keps/sig-auth/5681-conditional-authorization/README.md)).
- **Watch revocation:** the authorization filter runs once, then hands off to the handler; with no client timeout the watch lasts 1–2× the 1,800 s minimum ([filter](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/filters/authorization.go), [handler](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/get.go)). This is our code reading, not a documented statement.
- **Zanzibar:** trillions of ACLs, millions of checks per second, p95 under 10 ms over three years ([paper](https://research.google/pubs/zanzibar-googles-consistent-global-authorization-system/), abstract).
- **SpiceDB lists:** look up IDs if the user can see fewer than about 10,000 resources; otherwise check pages in bulk, or keep a local permission copy from a change stream. The copy scales best ([docs](https://authzed.com/docs/spicedb/modeling/protecting-a-list-endpoint)).
- **Cedar:** default deny; any satisfied `forbid` overrides. **Trap:** a policy that errors is skipped, so a broken `forbid` fails open ([authorization](https://docs.cedarpolicy.com/auth/authorization.html)). Schemas validate policies ([terminology](https://docs.cedarpolicy.com/overview/terminology.html)). The paper reports 28.7–35.2× faster than OpenFGA and 42.8–80.8× faster than Rego, from its own authors' benchmarks ([arXiv](https://arxiv.org/abs/2403.04651), search-only).
- Cedar is a Rust project, at v4.16.0 on 16 Dec 2026 ([releases](https://github.com/cedar-policy/cedar/releases)), and a CNCF Sandbox project ([AWS](https://aws.amazon.com/blogs/opensource/cedar-joins-cncf-as-a-sandbox-project), search-only). Its core crate contains a typed partial evaluator ([docs.rs](https://docs.rs/crate/cedar-policy-core/4.11.0/source/src/tpe/residual.rs), search-only); stability not verified.

### Inferences: recommended design
- **Principal, action, resource, context** all typed from the resource schemas. Every **command** is its own action (`PostgresDatabase::failover`), never a generic "update".
- **Streams:** at open, partially evaluate to a filter and push it into storage. Tag the stream with the policy revision. When a grant, membership or tree position changes, recompute the filter; send synthetic "removed" events for objects that leave the view, and cut the stream on full revocation. Set a bound on revocation lag (for example, 5 seconds) and publish it as an SLO.
- **Reading a secret value, a sensitive field, or `exec` output is a separate action** from reading the object.
- **Field level:** support "may change only these fields" on writes. On reads, limit redaction to schema-marked sensitive fields; arbitrary per-field read rules break caching and diffing.
- **Forbid that errors = deny.** Reject policies that do not type-check against every served schema version, and recheck when a schema changes.
- **Creating X that runs as Y requires `act-as` on Y.**
- **Consistency:** each write returns a revision; checks accept "at least as fresh as".
- **Approvals should key on consequences, with paths only as a routing hint.** Classify each plan into typed effects: creates, replaces, deletes data, opens network exposure, widens access, raises cost, leaves residency. Bind the approval to the plan hash and base revision. Path review cannot see that a one-line change replaces a database.

### Gaps
- No public benchmark found for partial-evaluation filters on high-volume watch streams. Prototype this first.
- Consequence-typed approvals are our inference; we found no product documenting them end to end.

## Q4. Policy engine

### Takeaway
One typed, side-effect-free engine in the API process, evaluated at four points. Offer webhooks only as a last-resort async check.

### Cited Findings
- Kubernetes recommends built-in CEL admission over webhooks, partly to avoid dependency loops in which an unavailable webhook blocks its own recovery ([webhook practices](https://kubernetes.io/docs/concepts/cluster-administration/admission-webhooks-good-practices/)). Mutating admission policy is GA since 1.36 ([feature gates](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/features/kube_features.go)).
- Validating policies can Deny, Warn or Audit, which supports staged rollout ([VAP](https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/)).
- Anyone who can create such a policy can block all writes to the cluster, so the right cannot be delegated to namespace admins ([KEP-5681](https://github.com/kubernetes/enhancements/blob/master/keps/sig-auth/5681-conditional-authorization/README.md)).
- Kyverno's 2026 advisories show three failure types: escaping the namespace through API calls ([GHSA-4pqm](https://github.com/kyverno/kyverno/security/advisories/GHSA-4pqm-wqq6-h9q2)); checking the controller's permission rather than the author's ([GHSA-q62c](https://github.com/kyverno/kyverno/security/advisories/GHSA-q62c-r9v2-cf64)); and no CEL cost limit, letting a tenant stall admission ([GHSA-m8p2](https://github.com/kyverno/kyverno/security/advisories/GHSA-m8p2-qqmx-j53x)).
- HashiCorp's HCL-based Terraform policy became GA by 26 Oct 2026, with a conversion agent for Sentinel and OPA libraries ([blog](https://hashicorp.com/blog/terraform-advances-infrastructure-lifecycle-management-for-the-agentic-era)). It evaluates at setup (provider and module source/version), plan, and after apply for values unknown until then. Post-apply violations are only reported ([docs](https://developer.hashicorp.com/terraform/policy)).

### Inferences
| Point | Evaluate | On failure |
|---|---|---|
| Package load | publisher, signature, version, requested rights | Block |
| Plan | effects, cost, residency; unknown values stay "unknown", never "pass" | Block, or require approval |
| Commit | same rules on the exact object and revision | Block |
| Runtime | drift, newly added policies, values learned after apply | Report; correct only if opted in |

- A policy over unknown values must return "undecided" and **pause before the dependent step**.
- Every policy carries a mode (`audit`, `warn`, `deny`) and a required replay against existing resources before `deny`. New policies never break running resources; they mark them non-compliant.
- A tenant's policy applies only in its own subtree and cannot name outside objects. All inputs are declared and preloaded. Every evaluation has a cost cap.
- Use Cedar for "who may do what" and CEL for schema validation and value checks. Avoid inventing a third language.
- Ship a starter library mapped to control IDs (encryption, public exposure, tags, regions, deletion protection, backups).

### Gaps
- Maturity of Rust CEL implementations not assessed here.

## Q5. Credentials, secrets, node identity

### Takeaway
A credential broker issues short-lived, per-operation credentials after the authorization decision. Controllers hold none. Secrets are references, never values, in specs, ledger and streams.

### Cited Findings
- Crossplane 2.x: if a resource omits its provider config it falls back to a `ClusterProviderConfig` named `default`; the namespaced kind applies only within its namespace ([docs](https://docs.crossplane.io/latest/managed-resources/managed-resources/)).
- Crossplane's RBAC manager gave each provider access to **every Secret in the cluster**, and a tenant could claim that by forging an owner reference. Fixed in 2.5.0, 2.4.4 and 2.3.8 ([GHSA-cpg7](https://github.com/crossplane/crossplane/security/advisories/GHSA-cpg7-487r-vw33)).
- HCP Terraform mints per-run credentials by OIDC and supports separate plan and apply roles ([docs](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/dynamic-provider-credentials/aws-configuration)). Providers and modules still get full access to the workspace's variables and state ([security model](https://developer.hashicorp.com/terraform/cloud-docs/architectural-details/security-model)).
- AWS STS: a session policy can only narrow a role. Limits are 2,048 characters, 10 managed policies and 50 tags; chained roles last at most one hour; the shortest session is 15 minutes; `SourceIdentity` persists through role chains ([AssumeRole](https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html)).
- Terraform 1.11+ write-only arguments are never stored in plan or state; a stored companion version number signals change ([docs](https://developer.hashicorp.com/terraform/language/manage-sensitive-data/write-only), search-only). HYOK encrypts state and plan with a customer key; losing the key can make state unreadable ([docs](https://developer.hashicorp.com/terraform/cloud-docs/hold-your-own-key), search-only).
- Argo CD leaks show common side channels: a project token exposing repository credentials ([CVE-2025-55190](https://github.com/argoproj/argo-cd/security/advisories/GHSA-786q-9hcg-v9ff)) and the last-applied annotation exposing cluster credentials ([GHSA-hr74](https://github.com/argoproj/argo-cd/security/advisories/GHSA-hr74-g9pw-j38m)).
- Nodes: the Kubernetes Node authorizer limits a kubelet to its own node, its pods, and their secrets ([docs](https://kubernetes.io/docs/reference/access-authn-authz/node/)). Pod certificates are GA since 1.37 ([feature gates](https://github.com/kubernetes/kubernetes/blob/master/pkg/features/kube_features.go)). SPIRE can attest nodes by TPM through a built-in DevID plugin ([package](https://pkg.go.dev/github.com/spiffe/spire@v1.8.9/pkg/agent/plugin/nodeattestor/tpmdevid/tpmutil)) or Bloomberg's endorsement-key plugin ([repo](https://github.com/bloomberg/spire-tpm-plugin)), both search-only.

### Inferences
- **Flow:** authorized plan step → broker checks the subtree's `CloudAccess` object → exchanges an OIDC token whose subject contains node ID, operation class and plan ID → requests a session narrowed to that step → hands it to one controller worker.
- **The 2,048-character limit means exact per-resource session policies will not always fit.** Generate tagged, pre-made role tiers (observe, operate, provision, destroy) and use session policy only to narrow further. `destroy` is a separate role, used only with an approval.
- **No default credential.** A missing `CloudAccess` is an error. Using one requires a `use` grant; seeing it in an ancestor is not enough.
- Observation runs on read-only credentials, so drift detection never holds write rights.
- **Secrets:** a `SecretRef` (store, path, version) plus a keyed fingerprint for change detection. Schemas mark `sensitive` and `write-only`; the API rejects plaintext there. Errors, logs, diffs and cloud responses pass the same redaction. Plan for crypto-shredding, because an append-only ledger cannot erase a leaked value.
- Support external secrets managers first; ship a small encrypted store for air-gapped bootstrap.
- Converted Terraform providers often return secrets in computed attributes. The converter must classify these, default unknown to sensitive, and test for leaks.

### Gaps
- Session-narrowing equivalents on Google Cloud (credential access boundaries) and Azure were not researched. Verify before promising uniform behaviour.

## Q6. Multi-tenancy isolation

### Takeaway
The tree gives soft tenancy. Hard tenancy needs a separate cell (storage, keys, controllers), assigned at a top-level node.

### Cited Findings
- Kubernetes docs: boundaries **within** a namespace "should be considered weak" ([RBAC practices](https://kubernetes.io/docs/concepts/security/rbac-good-practices/)). Per-tenant control planes solve most shared-API problems (noisy neighbours, policy blast radius, definition conflicts) at extra cost, but not data-plane isolation ([multi-tenancy](https://kubernetes.io/docs/concepts/security/multi-tenancy/)).
- kcp has an optional hard cap on total objects per workspace, because one workspace can degrade a whole shard; it is off by default ([docs](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/workspaces/object-count-limit.md)). Alpha shard migration blocks access to the workspace while it moves ([migration](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/sharding/migration.md)).
- HNC: anyone who can create subnamespaces can bypass plain per-namespace quotas, hence hierarchical quota ([concepts](https://github.com/kubernetes-retired/hierarchical-namespaces/blob/master/docs/user-guide/concepts.md)).

### Inferences
- **Cell = shard = residency boundary.** Assign whole subtrees to a cell; record the region as an enforced guardrail. Ancestors replicate only policy and definitions downward. A cross-region move is export/import with approval, not a re-parent.
- Budget by subtree on requests, open streams, stream bytes, stored objects, policy cost and controller queue slots. Limits are on by default.
- **Shared controllers:** each work item carries tenant node ID, plan ID and a scoped token. The API accepts writes only inside that scope. Ownership comes from server-set fields, never labels, annotations or owner references that a tenant can write.
- Share only first-party controllers; run others per tenant or sandboxed.

### Gaps
- No verified figures for subtree-fair queueing at the target scale.

## Q7. AI agents as principals

### Takeaway
Treat an agent as its own principal acting for a named human, with rights equal to the intersection of both, plus budgets and server-side approval. MCP handles connection auth, not infrastructure permissions.

### Cited Findings
- MCP authorization (read on the draft pages; examples use protocol version 2026-07-28): servers are OAuth 2.1 resource servers, must validate token audience, and **must not pass through** the client's token. Authorization is optional, and Dynamic Client Registration is deprecated in favour of Client ID Metadata Documents ([spec](https://modelcontextprotocol.io/specification/draft/basic/authorization), [security](https://modelcontextprotocol.io/specification/draft/basic/authorization/security-considerations)).
- Enterprise-Managed Authorization (stable spec dated 2026-07-28) lets the company identity provider issue an ID-JAG exchanged for an access token. Okta, Ping and others ship it; Keycloak support is experimental ([extension](https://modelcontextprotocol.io/extensions/auth/enterprise-managed-authorization)).
- AWS-managed MCP servers add `aws:ViaAWSMCPService` and `aws:CalledViaAWSMCP`, so policy can separate agent-routed calls from direct ones ([AWS](https://aws.amazon.com/blogs/security/understanding-iam-for-managed-aws-mcp-servers), search-only). Self-managed servers do not add them, and one practitioner reports the mark is lost if the agent runs code through Lambda ([post](https://dev.to/piiiico/aws-marked-the-agent-traffic-one-lambda-hop-later-the-mark-is-gone-2hp8), search-only).
- Microsoft Entra Agent ID gives agents directory identities and logs their sign-ins as agents ([docs](https://learn.microsoft.com/en-us/entra/agent-id/what-is-microsoft-entra-agent-id), search-only).
- HashiCorp's Terraform MCP server is GA and its remote version is in public preview; agents run under existing permissions, with no agent-specific approvals described ([26 Oct 2026](https://hashicorp.com/blog/terraform-advances-infrastructure-lifecycle-management-for-the-agentic-era)).
- A second 2026 incident: a coding agent deleted a startup's production database and its volume backups in one API call to the hosting provider ([Tom's Hardware](https://www.tomshardware.com/tech-industry/artificial-intelligence/claude-powered-ai-coding-agent-deletes-entire-company-database-in-9-seconds-backups-zapped-after-cursor-tool-powered-by-anthropics-claude-goes-rogue), search-only).

### Inferences
- Record `actor` (agent, model, session), `on_behalf_of` (human) and `approved_by` on every ledger entry. An agent can never approve its own plan, nor can the human whose session it uses when separation of duties applies.
- **Budgets per session:** objects changed, deletions, spend change, commands, wall time. Exceeding one pauses the session.
- Default agent role: read, plan and propose; run commands marked `reversible`. Data-destroying effects always need a human, whatever the agent's grants.
- Our planning must be side-effect free: controllers plan in a sandbox with read-only credentials and no open network. Otherwise "agents may only plan" repeats HashiCorp's caveat.
- Deletion protection and off-tree backups must sit outside the actor's own authority.
- Approval screens show server-computed effects, not the agent's summary.

### Gaps
- No settled standard found for multi-hop delegation; IETF work is still draft ([WorkOS overview](https://workos.com/blog/oauth-multi-hop-delegation-ai-agents), search-only). Google Cloud agent identity not verified.

## Q8. Enterprise checklist

### Takeaway
The ledger can supply most evidence if it is tamper-evident, exportable and keyed to controls. FedRAMP's move to automated evidence favours this.

### Cited Findings
- FedRAMP's Consolidated Rules become mandatory 1 Jan 2027; new Rev5 applications end 11 Jun 2027; the 20x Class B and C pipelines opened 31 Aug 2026 ([timeline](https://www.fedramp.gov/2026/timeline/index.md)). Class B maps to Low, C to Moderate, D to High ([FedRAMP](https://www.fedramp.gov/notices/0004)).
- 20x expects automated validation of Key Security Indicators, with evidence collected continuously ([KSIs](https://www.fedramp.gov/docs/key-security-indicators/), search-only).

### Inferences: minimum list
| Need | Design consequence |
|---|---|
| SSO and SCIM | Groups keyed by immutable IDs; deprovisioning cuts live streams and agent sessions |
| Audit export | Ledger hash-chained; OCSF/JSON streaming; reads of secrets and denied requests included |
| Separation of duties | Guardrail class: author ≠ approver ≠ policy owner; applies to agents |
| Break-glass | Separate hardware-backed role, time-boxed, alerts, mandatory review; works when SSO is down |
| SOC 2 / ISO / FedRAMP | Policy library tagged with control IDs; access-review report generated from grants |
| Air-gapped | Signed offline bundles of controllers, schemas and policies; no call-home; built-in secrets store, CA and issuer |
| Crypto | Choose a FIPS-validated module option early |

### Gaps
- SOC 2 and ISO 27001 control text not consulted. FIPS status of Rust crypto modules not checked.

## Where the evidence contradicts the idea
- **"Attach definitions to a namespace and they act on the subtree"** holds only with publisher identity, explicit binding and no shadowing.
- **"Namespaces as a tree"** has weak adoption evidence in Kubernetes (HNC) but strong evidence in every major cloud, where inheritance is computed rather than copied.
- **Fully streaming control plane** raises the cost of revocation; it needs live re-authorization designed in.
- **On-demand loaded, agent-converted controllers** are untrusted code next to cloud credentials. The broker, sandbox and scoped tokens are prerequisites, not hardening for later.
- **A tree alone is not tenant isolation.** Sell cells for hard tenancy.
