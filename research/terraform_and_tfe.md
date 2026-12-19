# Terraform, OpenTofu and Terraform Enterprise as design precedents

State as of 19 Dec 2026. Current releases: Terraform 1.17.3 (2 Dec 2026), OpenTofu 1.13.12 (17 Dec 2026), provider protocol 6.11, Terraform Enterprise (TFE) 2.1 (announced 11 Dec 2026). Source was read from shallow clones, not executed. Terraform file links are pinned to tag v1.17.3 unless stated. "Grep count" means my own pattern count over AWS provider 6.75.1 non-test service code (commit 2e4ba70, 18 Dec 2026). Those counts are approximate and include data sources and nested fields.

## Top 10 decision-relevant findings

1. **`terraform providers schema -json` is enough for types, not for behaviour.** It carries type, required/optional/computed, sensitive, write-only, deprecation, nesting and identity. It omits ForceNew/RequiresReplace, defaults, validators, ConflictsWith, diff suppression, CustomizeDiff and waiters. AWS alone has ~4,700 `ForceNew: true`, ~2,000 RequiresReplace references and ~11,000 validator references. Schema import is easy; the value is in provider code.
2. **Replacement is a runtime answer, not schema.** `requires_replace` is returned by the `PlanResourceChange` RPC. A typed model needs its own immutability/replace metadata, plus a planner function for conditional cases.
3. **A resource store removes the state *file*, not state.** Still needed: identity mapping, last-applied intent, dependency/ordering metadata, provider-private bytes, schema version, sensitivity marks. Upjet still persists private data when it wraps these providers.
4. **"Continuous reconcilers cannot plan" is going out of date.** Upjet merged a stateless, credential-free plan gRPC service (Sept–Oct 2026), and Crossplane CLI v2.6.0-rc.1 ships `simulate`. Not in stable v2.5.1. Copy the contract; do not treat plan as Terraform-only.
5. **Never auto-replace.** Terraform replaces after approval. Crossplane refuses and leaves the resource unsynced. A continuous system needs a third state: "blocked, needs approval".
6. **Terraform's plan is a contract with known holes**: unknown values, deferred data reads, provider inconsistency, and staleness detected only by state serial.
7. **Terraform actions are weaker than the proposed typed commands.** `InvokeAction` streams text progress and diagnostics. No typed result, no state effect. This is a real gap to fill.
8. **Out-of-band drift is the core weakness.** HCP health checks are scheduled, paid-tier only and never remediate. Continuous observation is a genuine advantage, but costs API quota.
9. **Licensing (not legal advice):** provider code, SDKs and the protocol `.proto` files are MPL-2.0. Terraform core since 1.6.0 is BUSL 1.1 and should not be ported or embedded. Core 1.5.7 and OpenTofu are MPL-2.0. TFE source is not public.
10. **Do not harvest schemas from registry.terraform.io.** Its terms limit downloads to use "with, or in support of, HashiCorp Terraform" and prohibit crawling and scraping. Use provider Git repositories.

## State: why it exists, and would a reconciled store remove it?

### Takeaway
State does four jobs: identity mapping, metadata, caching and coordination. A shared reconciled store solves coordination, locking and file-splitting. Identity, last-applied intent and private provider data remain.

### Cited Findings

**Why it exists**
- HashiCorp gives four reasons: mapping config to the real world, metadata such as dependencies, performance (attribute cache), and syncing between people. Each remote object is expected to bind to exactly one resource instance. — [State purpose](https://developer.hashicorp.com/terraform/language/state/purpose)
- Per-instance state holds schema version, attributes, identity and identity version, sensitive paths, opaque `Private` bytes, status (tainted), dependencies and create-before-destroy. — [instance_object_src.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/states/instance_object_src.go)
- Create-before-destroy had to move into state because resources present only in state still need ordering. — [OpenTofu RFC 20250728](https://github.com/opentofu/opentofu/blob/main/rfc/20250728-execution-architecture.md)
- Upjet, which runs Terraform providers under Crossplane, reads provider-private bytes back from an annotation on the resource. — [upjet files.go](https://github.com/crossplane/upjet/blob/main/pkg/terraform/files.go)

**Secrets in state**
- "Storing sensitive values in state files" was opened in 2014 (534 upvotes) and closed in May 2025. — [#516](https://github.com/hashicorp/terraform/issues/516)
- The fix was partial: write-only arguments (Terraform 1.11+) never reach plan or state. The cost is that changes cannot be diffed, so providers pair them with a `_wo_version` counter. — [Write-only docs](https://developer.hashicorp.com/terraform/language/manage-sensitive-data/write-only)
- Adoption is thin: 22 `WriteOnly: true` against 288 `Sensitive: true` in the AWS provider (grep count). — [terraform-provider-aws](https://github.com/hashicorp/terraform-provider-aws)
- Saved plan files still hold sensitive values in cleartext. — [plan command](https://developer.hashicorp.com/terraform/cli/commands/plan)
- OpenTofu encrypts state and plan at rest (AES-GCM; AWS/GCP/Azure/OpenBao key providers; `fallback` for rotation). — [OpenTofu encryption](https://opentofu.org/docs/language/state/encryption/)

**Blast radius, refresh cost, rate limits**
- Users report a three-way trap: more parallelism hits provider rate limits, disabling refresh risks inconsistency, and splitting state creates its own problems. — [#35290](https://github.com/hashicorp/terraform/issues/35290)
- Terraform 1.17 answered with `-minimal-refresh`: plan first, refresh only resources with a proposed change. — [1.17 changelog](https://github.com/hashicorp/terraform/blob/v1.17/CHANGELOG.md). Drift on unchanged resources can go unnoticed. — [plan command](https://developer.hashicorp.com/terraform/cli/commands/plan)
- OpenTofu's equivalent request is still open (132 upvotes). — [opentofu #1703](https://github.com/opentofu/opentofu/issues/1703). So is an issue on monolithic root modules. — [opentofu #2860](https://github.com/opentofu/opentofu/issues/2860)
- OpenTofu maintainers list "lack of provider bulk actions" and "near global state access" as known performance problems. — [RFC 20250728](https://github.com/opentofu/opentofu/blob/main/rfc/20250728-execution-architecture.md)

**State surgery**
- `state mv` was out-of-band, so config and state disagreed for a window in which another run could destroy the objects. Declarative refactoring blocks fixed this, but run as a pre-processing step with static-only expressions. — [RFC 20250728](https://github.com/opentofu/opentofu/blob/main/rfc/20250728-execution-architecture.md)
- `MoveResourceState` lets a provider translate state across resource types. — [tfplugin6.proto](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/plugin-protocol/tfplugin6.proto)
- "Forget without destroying" is now a lifecycle flag, `destroy = false`, in both [OpenTofu 1.12](https://github.com/opentofu/opentofu/blob/v1.12/CHANGELOG.md) and [Terraform 1.16](https://github.com/hashicorp/terraform/blob/v1.16/CHANGELOG.md). `prevent_destroy` erroring instead of skipping has been an open complaint since 2015 (495 upvotes). — [#3874](https://github.com/hashicorp/terraform/issues/3874)

**Partial apply, lost state, existing objects**
- If the backend write fails after apply, Terraform writes `errored.tfstate` locally and tells the user to run `state push`. — [backend_apply.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/backend/local/backend_apply.go)
- A provider bug can corrupt forward and backward paths at once. AWS 5.86.0 broke S3 lifecycle rules with "inconsistent result after apply" (161 upvotes), and pinning back to 5.85.0 failed because state was "created by a newer provider version". — [aws #41268](https://github.com/hashicorp/terraform-provider-aws/issues/41268)
- Import began as a per-type opaque string ID. Resource identity adds a typed, versioned schema meant to include account, endpoint and location, enough to compare two objects with no other data. — [tfplugin6.proto](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/plugin-protocol/tfplugin6.proto)
- Coverage is partial: 583 of 1,769 AWS managed resources (about 33%) carry identity annotations (my parse). — [terraform-provider-aws](https://github.com/hashicorp/terraform-provider-aws)

### Inferences
- Store four separate records per resource: desired, last-applied, observed, provider-private. Terraform folds the last three into one blob, which is why normalisation and drift get confused.
- Make typed identity mandatory and unique-indexed. "Already exists" then becomes a detectable adopt-or-conflict decision, and losing the store becomes recoverable by list plus identity match.
- Record create intent in the ledger before the cloud call, so a crash between create and record leaves a trace.
- Rename, move, forget and adopt should be typed ledger commands, not file edits.
- Keep secrets as references plus a version or hash. Do not store values in the ledger: an append-only ledger makes leaked values permanent.
- Splitting by blast radius stays useful for permission and failure isolation even without files. The namespace tree can carry it.

### Gaps
- No reliable public figure found for refresh time per resource or the frequency of lost state.

## Plan and apply: what a plan guarantees, and what it means under continuous reconciliation

### Takeaway
A Terraform plan is a checked prediction: known values must hold, unknown values may become anything of the right type. A continuous system can offer the same per change, if it treats a plan as an approval bound to specific versions rather than a one-off file.

### Cited Findings

**Guarantees**
- `PlanResourceChange` runs twice: at plan time and again during apply with a fully known config. Values known in the first plan must be identical in the second, and identical again in the applied result. Unknown values may take any conforming value. — [Change lifecycle](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/resource-instance-change-lifecycle.md)
- The provider must preserve the user's own serialisation and must not return the API's normalised form. `ReadResource` must separate normalisation from drift, and is "best effort". — [Change lifecycle](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/resource-instance-change-lifecycle.md)

**Holes**
- The original SDK is exempt from these consistency errors; they are only logged. — [Change lifecycle](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/resource-instance-change-lifecycle.md). About 70% of AWS managed resources (1,240 of 1,775 annotations) still use that SDK (grep count). — [terraform-provider-aws](https://github.com/hashicorp/terraform-provider-aws)
- Searches of the AWS provider tracker for "inconsistent final plan" and "inconsistent result after apply" match about 300 issues each. The top one, on `tags_all`, has 356 upvotes. — [aws #19583](https://github.com/hashicorp/terraform-provider-aws/issues/19583)
- A saved plan is rejected as stale only when state serial or lineage changed. Cloud-side changes after planning are not checked at this point. — [backend_local.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/backend/local/backend_local.go)
- Data sources are read at apply time when their config depends on a resource changing in the same plan. — [Data sources](https://developer.hashicorp.com/terraform/language/data-sources)
- Unknown `count`/`for_each` still block planning in stable CLI builds. "Deferred actions" exist only behind `-allow-deferral` in alpha builds. — [CHANGELOG on main](https://github.com/hashicorp/terraform/blob/main/CHANGELOG.md)
- Stacks do use deferral, and need repeated plan-and-apply cycles. A policy that passes in one cycle may fail in the next. — [Stacks policy](https://developer.hashicorp.com/terraform/cloud-docs/stacks/policy-enforcement)

**Crossplane**
- The dry-run request dates from October 2020 and is still open (116 upvotes). It singles out destroy-and-recreate as the case people need to see. — [crossplane #1805](https://github.com/crossplane/crossplane/issues/1805)
- Upjet maintainers say the field-level diff "is computed today, and thrown away" on every reconcile. Comparing spec with status cannot see forced replacement, defaults or CustomizeDiff logic. — [Upjet plan service](https://github.com/crossplane/upjet/blob/main/design/one-pager-upjet-plan-service.md)
- Their plan service is stateless and credential-free, and marks each field with `requires_replace`, origin (user or provider) and absence reason (unknown, sensitive, unresolved). It is labelled alpha. It works from last-observed state, like `-refresh=false`. — [Upjet plan service](https://github.com/crossplane/upjet/blob/main/design/one-pager-upjet-plan-service.md)
- `crossplane resource simulate` is in [v2.6.0-rc.1](https://github.com/crossplane/cli/blob/v2.6.0-rc.1/cmd/crossplane/simulate/help/simulate.md), not in the stable [v2.5.1 reference](https://docs.crossplane.io/cli/latest/command-reference/).
- A Crossplane provider never replaces on update. The resource goes unsynced until a human acts. — [Upjet plan service](https://github.com/crossplane/upjet/blob/main/design/one-pager-upjet-plan-service.md)
- Upbound's full-control-plane simulation is weaker: "The only completion criteria for a simulation is time." — [Upbound simulations](https://docs.upbound.io/manuals/cli/howtos/simulations/)

### Inferences
- Why reconcilers lacked a plan: the write *is* the apply, composition converges over several loops, and controllers return only up-to-date or not.
- Proposed meaning of plan: a stored object computed from (desired revision, observed revision, controller version, policy version). Approval binds to that tuple. Apply re-plans and proceeds only if the new plan is no worse on create/update/replace/delete and all known values match; otherwise it returns to approval.
- Split changes by risk. In-place, reversible changes can auto-converge. Replace, delete and data-loss changes should need an approval, including when caused by drift or a controller upgrade.
- Make `plan` a mandatory, side-effect-free controller method from day one. Retrofitting took Crossplane about six years.
- Multi-step graphs need honest partial plans: show "unknown until X exists" and say which later steps will need re-approval.
- Enforce plan/result consistency strictly for every controller, with no legacy exemption. Use it as an automatic conformance test for converted controllers.

### Gaps
- `simulate` was not run; its accuracy on real providers is unverified.

## The provider protocol: what is in the schema and what is hidden in code

### Takeaway
The protocol is a good skeleton to learn from and is MPL-licensed. The schema tells you shape, not lifecycle.

### Cited Findings

**RPC groups** (all from [tfplugin6.proto, protocol 6.11](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/plugin-protocol/tfplugin6.proto))
- Schema and config: `GetMetadata`, `GetProviderSchema`, `GetResourceIdentitySchemas`, `ValidateProviderConfig`, `ValidateResourceConfig`, `ConfigureProvider`.
- Lifecycle: `ReadResource`, `PlanResourceChange`, `ApplyResourceChange`, `ImportResourceState`, `MoveResourceState`, `UpgradeResourceState`, `UpgradeResourceIdentity`, `GenerateResourceConfig`.
- Other kinds: data sources, functions, ephemeral resources (open/renew/close), list resources (streamed), actions (plan, streamed invoke), pluggable state stores (read/write/lock).
- Almost everything is unary request/response. Only list results, action progress and state bytes stream. `ApplyResourceChange` has no progress or checkpoint message.
- `ReadResource` deliberately receives no configuration.

**What `providers schema -json` contains** ([provider.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/command/jsonprovider/provider.go), [attribute.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/command/jsonprovider/attribute.go), [block.go](https://github.com/hashicorp/terraform/blob/v1.17.3/internal/command/jsonprovider/block.go))
- Schemas for provider, resources, data sources, ephemeral resources, list resources, identity, actions, state stores and function signatures.
- Per attribute: type, nested type, description, required, optional, computed, sensitive, write_only, deprecated and message.
- Per block: nesting mode, min/max items. Per resource: schema version.

**What it omits**
- It drops one thing that *is* on the wire: the new block-level `computed` flag (compare the `Schema.Block` message with block.go).
- The rest never leaves the provider. The older SDK's `Schema` struct has ForceNew, DiffSuppressFunc, Default, DefaultFunc, StateFunc, ConflictsWith, ExactlyOneOf, AtLeastOneOf, RequiredWith, ValidateFunc and Set hash. — [schema.go](https://github.com/hashicorp/terraform-plugin-sdk/blob/main/helper/schema/schema.go). The conversion to the wire copies none of these as fields. — [core_schema.go](https://github.com/hashicorp/terraform-plugin-sdk/blob/main/helper/schema/core_schema.go)
- The newer framework is the same: validators, plan modifiers and defaults are not converted. — [schema_attribute.go](https://github.com/hashicorp/terraform-plugin-framework/blob/main/internal/toproto6/schema_attribute.go)
- Integers and floats collapse to "number". A required field with an environment default is reported as optional, so output can vary with environment variables. — [core_schema.go](https://github.com/hashicorp/terraform-plugin-sdk/blob/main/helper/schema/core_schema.go)

**How much is hidden in AWS** (grep counts, [terraform-provider-aws](https://github.com/hashicorp/terraform-provider-aws))

| Semantics | Occurrences |
|---|---|
| `ForceNew: true` | 4,741 |
| RequiresReplace references | 2,012 |
| ValidateFunc / ValidateDiagFunc | 7,863 |
| `Validators:` | 3,255 |
| ConflictsWith / ExactlyOneOf / AtLeastOneOf / RequiredWith | 1,315 |
| `Default:` | 1,700 |
| DiffSuppressFunc | 553 |
| CustomizeDiff / ModifyPlan | 142 / 18 |
| StateChangeConf waiters | 1,560 |
| Retry helpers (mostly eventual consistency) | 1,277 |

### Inferences
- Extraction has three tiers. Types come from JSON. Declarative flags (ForceNew, Default, ConflictsWith, static validators) come from parsing Go source or loading the provider in-process. Functions (DiffSuppress, CustomizeDiff, waiters, retries) need translation and tests.
- Our schema language should make these first-class: immutable, replace-when(expression), default, server-defaulted, equivalence/normaliser, mutually exclusive, write-only, identity, timeouts, async-poll.
- Retry and waiter logic holds much of the provider's accumulated operational knowledge. An automated conversion that only checks types will lose it. Differential testing against the Go provider through its RPC interface is the natural oracle.
- A bidirectional stream suits apply: progress, checkpoints (save ID as soon as it exists), cancellation. Keep plan and validate as pure calls.

### Gaps
- Only AWS was counted. Azure and Google may differ.

## Recent features (Terraform 1.14–1.17, OpenTofu 1.10–1.13)

### Takeaway
Terraform is moving towards day-2 actions, discovery and built-in policy. OpenTofu has diverged on encryption and language ergonomics and has none of actions, query or stacks.

### Cited Findings
- **Actions (1.14, Nov 2025):** provider-defined operations outside CRUD, triggered by lifecycle events or the CLI. — [1.14 changelog](https://github.com/hashicorp/terraform/blob/v1.14/CHANGELOG.md). "Actions do not affect resource state." `-invoke` runs only the named action. — [Invoke actions](https://developer.hashicorp.com/terraform/language/invoke-actions)
- 1.16 (Aug 2026) added destroy events and `on_failure` = halt, taint or continue. — [1.16 changelog](https://github.com/hashicorp/terraform/blob/v1.16/CHANGELOG.md)
- The wire contract returns only progress text and final diagnostics. — [tfplugin6.proto](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/plugin-protocol/tfplugin6.proto)
- AWS ships 12 actions against ~1,775 managed resources (grep count), such as `aws_lambda_invoke`, `aws_ec2_stop_instance` and `aws_dynamodb_create_backup`. — [terraform-provider-aws](https://github.com/hashicorp/terraform-provider-aws)
- **Query/list (1.14):** `terraform query` lists existing infrastructure and can generate import config. — [1.14 changelog](https://github.com/hashicorp/terraform/blob/v1.14/CHANGELOG.md). AWS has 291 list resources (grep count).
- **Terraform Policy (GA in 1.17, Oct 2026):** HCL policies run at setup, plan and apply time, including post-apply checks on provider-computed values. — [Terraform policy](https://developer.hashicorp.com/terraform/policy), [1.17 changelog](https://github.com/hashicorp/terraform/blob/v1.17/CHANGELOG.md)
- **Stacks:** HCP Terraform only. Limits: 20 deployments, 100 components and 10,000 resources per Stack. — [Stacks](https://developer.hashicorp.com/terraform/language/stacks)
- **OpenTofu only:** state/plan encryption; `enabled` meta-argument ([1.11](https://github.com/opentofu/opentofu/blob/v1.11/CHANGELOG.md)); OCI registries for modules and provider mirrors ([1.10](https://github.com/opentofu/opentofu/blob/v1.10/CHANGELOG.md)); provider `for_each` ([#300](https://github.com/opentofu/opentofu/issues/300)).
- **Missing in OpenTofu, open and undecided:** [actions](https://github.com/opentofu/opentofu/issues/3309) (145 upvotes), [query/list](https://github.com/opentofu/opentofu/issues/3787), [stacks](https://github.com/opentofu/opentofu/issues/931) (207).
- CDK for Terraform is archived. — [terraform-cdk](https://github.com/hashicorp/terraform-cdk)

### Inferences
- Typed commands should go beyond actions on five points: typed result, target identity and precondition, idempotency key, ledger entry, and declared effect on desired state. The last matters most: `stop_instance` on a resource whose spec says "running" will be reverted by a continuous reconciler unless the command also changes intent.
- Discovery should be a required controller capability. It powers import, unmanaged-resource reports and store recovery.

### Gaps
- Actual usage levels of actions and Stacks are not public.

## TFE / HCP Terraform: what an enterprise replacement must match

### Takeaway
The must-haves are governance around a change: approval, policy, identity, audit, short-lived credentials, private execution. The loudest complaint I found is per-resource pricing.

### Cited Findings

| Capability | Behaviour today | Source |
|---|---|---|
| Runs | Per-workspace serial queue; approval by default; optional auto-apply | [Remote operations](https://developer.hashicorp.com/terraform/cloud-docs/run/remote-operations) |
| Concurrency | 1 / 3 / 10 / 200 remote runs (Free/Essentials/Standard/Premium) | [Plans](https://developer.hashicorp.com/terraform/cloud-docs/overview) |
| Policy | Sentinel, OPA, and now Terraform Policy | [TFE 2.1](https://hashicorp.com/blog/terraform-enterprise-21-advancing-governance-automation-and-infrastructure-operat) |
| Run tasks | Webhooks at pre-plan, post-plan, pre-apply, post-apply; advisory or mandatory | [Run tasks](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/settings/run-tasks) |
| Drift | Scheduled (docs use 24 h as the example); Standard/Premium; never remediates; pauses after a failed run | [Health](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/health) |
| Credentials | OIDC token per run; separate plan and apply roles | [Dynamic credentials](https://developer.hashicorp.com/terraform/cloud-docs/workspaces/dynamic-provider-credentials) |
| Audit | 14-day retention through an API; API not offered for TFE | [Audit trails](https://developer.hashicorp.com/terraform/cloud-docs/api-docs/audit-trails) |
| Identity | SAML on all plans; SCIM added 1 Oct 2026 | [Plans](https://developer.hashicorp.com/terraform/cloud-docs/overview), [Changelog](https://developer.hashicorp.com/terraform/cloud-docs/changelog) |
| Recent | Workspace/Stack restore, retention controls, No Code Search (import from UI), Actions page, cost task (beta) | [TFE 2.1](https://hashicorp.com/blog/terraform-enterprise-21-advancing-governance-automation-and-infrastructure-operat) |
| AI access | Remote MCP server, beta (Nov 2026) | [Changelog](https://developer.hashicorp.com/terraform/cloud-docs/changelog) |

- Pricing is per managed resource per hour, on hourly peak; null resources are excluded. The table dated 1 July 2025 starts at $0.0001359/h (Standard) and $0.0009511/h (Plus). — [Consumption table](https://www.hashicorp.com/en/pricing/consumption-table)
- A competitor lists $0.10, $0.47 and $0.99 per resource per month as of June 2026, and notes a security group with 9 separate rules bills as 10 resources. — [Scalr](https://scalr.com/learning-center/terraform-cloud-pricing-changes) (vendor source, treat with caution)
- Practitioners describe a "100x" price hike that made them leave ([HN, Dec 2025](https://news.ycombinator.com/item?id=46193010)) and a "perverse incentive" against small, well-factored resources ([HN, June 2023](https://news.ycombinator.com/item?id=36236041)). These are anecdotes.
- Vendor survey: 8% have automated drift remediation; 17% have no drift detection. — [Firefly 2025](https://firefly.ai/state-of-iac-2025) (vendor source, read via search summary only)

### Inferences
- A long-retention ledger beats the 14-day audit trail directly. It is the clearest enterprise differentiator.
- Keep separate read/plan and write/apply identities. A continuously running controller otherwise holds standing write credentials, which is *worse* than per-run OIDC. Mint short-lived credentials per operation.
- Keep the Git pull-request flow: plan on the PR, approve, then merge. Users will not trade it for direct writes.
- Avoid per-resource pricing. Our model encourages many small typed sub-resources.

### Gaps
- Official docs conflict on audit logging for Standard and on policy in the Free plan ([Plans](https://developer.hashicorp.com/terraform/cloud-docs/overview)).
- No neutral data on which TFE features are most valued; the ranking above is my judgement.

## Licensing: what may be read, ported or run (facts with sources, not legal advice)

### Takeaway
Build from MPL-2.0 sources: providers, SDKs, protocol files, OpenTofu. Keep BUSL core and the HashiCorp registry out of the build and the product.

### Cited Findings
- Terraform 1.6.0 (4 Oct 2023) and later is BUSL 1.1; the licensor is now IBM. Production use is allowed unless the work is offered to third parties "on a hosted or embedded basis in order to compete" with IBM's paid versions. "Competitive" means paid, including paid support, and significantly overlapping. — [LICENSE](https://github.com/hashicorp/terraform/blob/v1.17.3/LICENSE)
- "Embedded" also covers packaging so that Terraform "must be accessed or downloaded" for the competing product to work. Non-production use, copying and derivative works are allowed, but derivatives stay under BUSL. — [LICENSE](https://github.com/hashicorp/terraform/blob/v1.17.3/LICENSE)
- Each version converts to MPL-2.0 four years after publication. — [LICENSE](https://github.com/hashicorp/terraform/blob/v1.17.3/LICENSE). For 1.6.0 that is October 2027 by my arithmetic.
- The plugin-protocol directory inside the core repository has its own MPL-2.0 licence. — [plugin-protocol/LICENSE](https://github.com/hashicorp/terraform/blob/v1.17.3/docs/plugin-protocol/LICENSE)
- GitHub lists MPL-2.0 for the [AWS](https://github.com/hashicorp/terraform-provider-aws), [AzureRM](https://github.com/hashicorp/terraform-provider-azurerm) and [Google](https://github.com/hashicorp/terraform-provider-google) providers, [terraform-json](https://github.com/hashicorp/terraform-json) and [go-tfe](https://github.com/hashicorp/go-tfe); the [plugin framework](https://github.com/hashicorp/terraform-plugin-framework/blob/main/LICENSE) and [OpenTofu](https://github.com/opentofu/opentofu/blob/main/LICENSE) licence files say the same.
- MPL-2.0 is file-level. "Modifications" include any new file that "contains any Covered Software", and executables must come with source for covered files. — [MPL text](https://github.com/hashicorp/terraform-plugin-framework/blob/main/LICENSE). Files with no MPL code can stay proprietary. — [MPL FAQ](https://www.mozilla.org/en-US/MPL/2.0/FAQ/)
- Registry terms: downloads "solely for use with, or in support of, HashiCorp Terraform"; no storing a "significant portion" of content; crawling, scraping and spidering "strictly prohibited". — [Registry terms](https://registry.terraform.io/terms) (text read from the page's script bundle; the page is client-rendered and shows no date)
- The OpenTofu registry is an index; packages are hosted on GitHub. — [Registry policy](https://github.com/opentofu/registry/blob/main/POLICY.md)
- TFE ships as versioned container images with digests. — [TFE releases](https://developer.hashicorp.com/terraform/enterprise/releases/2.0.x). I found no public source repository.

### Inferences
- Treat machine-translated Rust controllers as likely MPL-covered: keep the licence header and provenance per file, and publish them. The MPL FAQ does not address translation, so get counsel's view before the conversion programme starts.
- Extract schemas by calling `GetProviderSchema` directly with our own client built from the MPL `.proto`, against provider binaries built from source or GitHub releases. This avoids BUSL code and the HashiCorp registry. `tofu providers schema -json` is a second option, but its output type has no actions, list resources or state stores ([OpenTofu provider.go](https://github.com/opentofu/opentofu/blob/main/internal/command/jsonprovider/provider.go)).
- "Regularly look up Terraform code" needs a rule: read OpenTofu or Terraform 1.5.7 for core logic, and provider repositories for resources. Do not port post-1.5.7 core source.

### Gaps
- The HashiCorp licence FAQ answers could not be read (bot check). The LICENSE file was used instead.
- Community provider licences vary and were not surveyed.
