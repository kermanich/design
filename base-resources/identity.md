# Identity

Status: design, 2026-12-19. OpenBao's signing was tested on a laptop (section 6). Nothing of ours is built. Numbers marked *(estimate)* are ours.

## 1. What it is

Who a workload is, in a form that other workloads, databases and clouds can check without asking kermanich.

**Every workload has one without anybody creating it.** Each `Service`, `StatefulService`, `NodeService` and `Job` gets its own permanent ID, the same for all copies and versions. There is no shared default as in Kubernetes, and a container receives nothing it did not ask for.

**An `Identity` object is written only when:**
- several workloads must be the same party, for example a `Service` and its migration `Job`
- it must outlive a rename or a replacement of the workload
- an outside company or a hand-written cloud policy trusts it
- it describes somebody outside, such as a GitHub Actions job or a workload of another installation

**It is not:**
- **for people.** They sign in through the company's identity provider, in the core.
- **for kermanich's own engines.** The credential broker has its own issuer (section 6).
- **permission.** Grants live on the resource being used.
- **for host names.** A certificate that proves `orders.example.com` comes from `Domain`.

## 2. Contract

| Form | Content | Life |
|---|---|---|
| Name | [SPIFFE ID](https://github.com/spiffe/spiffe/blob/main/standards/SPIFFE-ID.md): `spiffe://eu-prod.id.example.com/w/01k9x3m7q2v8r4t6w0y1z5abcd`. 60 bytes; Google allows [127](https://docs.cloud.google.com/iam/quotas) | forever |
| Token | OIDC-compatible JWT, also a valid [JWT-SVID](https://github.com/spiffe/spiffe/blob/main/standards/JWT-SVID.md). RS256, the only one [Azure supports](https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations). Exactly one audience | 1 hour |
| Certificate | [X.509-SVID](https://github.com/spiffe/spiffe/blob/main/standards/X509-SVID.md), ECDSA P-256. The bare ID is also the common name, because AWS needs a subject | 24 hours |
| Local API | [SPIFFE Workload API](https://github.com/spiffe/spiffe/blob/main/standards/SPIFFE_Workload_API.md), opt-in. Five calls, and SPIFFE-aware programs work unchanged | – |

- **The name holds an ID and no path.** A rename or namespace move changes nothing outside. AWS reads only `sub`, `aud` and `amr` from a custom issuer ([keys](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_iam-condition-keys.html)), so the subject must carry everything that matters. Readable names are extra claims, for logs only. **Cost:** cloud policies are hard to read, so kermanich writes the name into role descriptions.
- **IDs are never reused.** A workload deleted and created again is a stranger to everybody outside.
- **One trust domain per installation**, chosen at bootstrap and hard to change.

## 3. Example

Most users write no identity at all:

```yaml
kind: Service
name: orders
spec:
  uses:
    - {ref: Bucket/invoices, as: INVOICES, access: read}
```

The plan shows what this opens:

```
~ Service/orders      identity 01k9x3m7… (unchanged)
+ Bucket/invoices     Service/orders may read                  from uses
    + aws role        kermanich-01k9x3m7…, trusts exactly this identity     exact
    + aws policy      grant-01kb07…: s3:GetObject, s3:ListBucket            exact
                      on invoices-01k8… only
    copies start after the grant has been seen working                      estimated: 1 min
```

A shared identity, a grant to another namespace, and an outsider:

```yaml
kind: Identity
name: billing
spec: {id: 01k9z8…}              # written by kermanich, kept in Git
---
kind: Job
name: migrate
spec:
  identity: {as: Identity/billing}
---
kind: Identity
name: release-pipeline
spec:
  external: {issuer: https://token.actions.githubusercontent.com, subject: "repo:acme@123/shop@456:ref:refs/heads/main"}
---
kind: Bucket
name: reports
spec:
  access:
    - {to: Identity/billing, role: write}
    - {to: /finance/Service/export, role: read}      # other namespace
```

## 4. Fields

**`Identity`**

| Field | Meaning | Default | A change |
|---|---|---|---|
| `id` | permanent ID. In Git, so it survives the loss of the store. A copied file with the same ID is refused while the original exists | written by kermanich | refused |
| `external` | issuer and exact subject of an outsider. No wildcards. The issuer must be listed in the root repository | – | in place |
| `provider` | adopt an existing AWS role, Google service account or Azure managed identity | – | in place, new grants first |

**In the `Pod` template, under `identity`**

| Field | Meaning | Default | A change |
|---|---|---|---|
| `as` | act as this `Identity` of the same namespace | own identity | new version |
| `tokens` | list of `audience` and `file`, for parties kermanich does not know | none | new version |
| `certificate` | `tls.crt`, `tls.key` and `ca.crt` in `/run/identity`, in memory only | off | new version |
| `spiffe` | mount the Workload API socket | off | new version |

**On every resource that can be used: `access`**, a list of `to` and `role`. Each type defines its roles and what they mean in each class.

**Rules for grants:**
1. **Same namespace:** `uses` creates the grant, because both sides have the same owner. A guardrail can switch this off for a subtree. `Secret` is stricter and always needs an `access` entry.
2. **Other namespace:** the resource's owner writes `access`. Otherwise the plan waits and prints the missing line.
3. **Names are resolved to IDs once.** If a name in another namespace later means a new ID, the grant is held until its owner confirms. Inside one namespace it follows the name, visible in the plan.
4. `as` gives a workload everything the identity may do. The plan lists it.

## 5. Classes

There is one identity system per installation, so this is a setting in the root repository, not a class per namespace.

| | `dev` | `standard` (production, no cloud) | on AWS | on Google | on Azure |
|---|---|---|---|---|---|
| Who signs | OpenBao, 1 copy | OpenBao, 3 copies per cell, asked only by the [couriers](secret.md) | same | same | same |
| Signing key at rest | in OpenBao, unlocked by a file | in OpenBao, unlocked by each machine's TPM | unlocked through the cloud's key service | same | same |
| Node proves itself by | being the only one | TPM, else join token | signed AWS statement | instance token | signed instance data |
| `survives` | process | machine; zone with members in 3 zones | same | same | same |
| Downtime of running copies | 0 | 0 | 0 | 0 | 0 |
| Memory | OpenBao and courier are counted in [`Secret`](secret.md); 3 MiB per node agent *(estimate)* | same | same | same | same |
| CPU *(estimate from measured signing)* | 0 | at 100,000 copies on 5,000 nodes: 56 tokens a second per audience and 2 certificates, under a tenth of a core | same | same | same |

It holds no data, so `maxDataLoss` does not apply. Later: where our agent cannot run (Fargate, Cloud Run), the workload gets the cloud role directly, and a courier exchanges the cloud's token for ours ([AWS can issue one](https://docs.aws.amazon.com/IAM/latest/UserGuide/id_roles_providers_outbound.html)).

**Grants in each place:**

| | Identity becomes | Grant becomes | Limit to plan for |
|---|---|---|---|
| Own nodes | certificate, token, or a password of the engine | role inside the engine | – |
| AWS | one role per identity and account, trusting one `sub` and one `aud` | one inline policy per grant | 1,000 roles, up to 10,000 on request; 10,240 characters of inline policy per role ([quotas](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_iam-quotas.html)) |
| Google | nothing: the [subject is granted directly](https://docs.cloud.google.com/iam/docs/workload-identity-federation) | entry in the resource's policy | 1,500 principals per policy |
| Azure | one managed identity with one federated credential | role assignment on the resource | [4,000 assignments per subscription](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshoot-limits), fixed |

## 6. How it works on our own nodes

### Why not SPIRE
SPIRE is healthy: CNCF graduated, Apache-2.0, [1.16.1 on 2026-12-14](https://github.com/spiffe/spire/releases), and Uber runs it on [more than 250,000 nodes](https://www.uber.com/blog/our-journey-adopting-spiffe-spire). We still do not use it. SPIRE needs a SQL database, which here would be our own `Postgres`: a circle. That database is also ["the biggest performance bottleneck"](https://spiffe.io/docs/latest/planning/scaling_spire/), and its list of who runs where would duplicate our placement table. We take its formats and leave the signing to OpenBao. **Cost:** the courier, which decides what gets signed, is security-critical code of ours and needs an outside review. Existing SPIRE installations can be trusted through their published keys.

### How a node proves what it is

| Node | Proof | Weak point |
|---|---|---|
| With TPM 2.0 | the inventory lists the TPM's built-in key; a challenge shows that the node's key lives in that chip | proves which machine, not that its software is honest |
| Cloud machine | a statement signed by the cloud, accepted once, before any workload runs, for an instance that kermanich itself created | trusts the cloud. Once only, because any process on an AWS machine [can read its instance document](https://github.com/spiffe/spire/blob/main/doc/plugin_server_nodeattestor_aws_iid.md) |
| Neither | a join token: one use, 15 minutes, for one named node | the key is a file, so a copied disk is a copied node. Two sessions with one key block both and raise an alarm |

**Node keys do not expire.** The core's list of nodes decides who is valid.

### Who signs
**OpenBao holds the keys and signs. The courier decides what is signed.** A courier runs beside each of the three OpenBao members of a cell and is described in [`secret.md`](secret.md). It keeps one table, in memory and on disk: which copy, with which identity and audiences, is on which node (25 MB for 250,000 copies, *estimate*). If the core is gone, it continues with its last table without time limit. It holds no signing key.

A node agent asks any courier over a connection proven by the node key. The courier allows only copies on that node and audiences in their spec. Workload keys never leave the node: the agent sends a signing request with the public key. Each Pod has its own socket, which identifies the caller.

| | In OpenBao | Why so |
|---|---|---|
| Certificates | PKI engine `identity-ca/`, role `workload`: ECDSA P-256, 24 hours, only `spiffe://<trust domain>/w/*`, no host names or addresses, `no_store` | without storing, [every member can sign, not only the active one](https://openbao.org/docs/secrets/pki/considerations/), and 200,000 certificates a day leave nothing to clean up. The audit file lists them |
| Tokens | transit engine, key `signing/workload-token`, RSA-2048. The courier builds the JWT, OpenBao signs it | OpenBao's own [identity tokens](https://openbao.org/docs/secrets/identity/identity-token/) always carry its internal entity ID as subject. Ours must carry the SPIFFE ID |

**What OpenBao does not check.** It accepts a certificate request with two SPIFFE IDs or with none (tested). It ignores names inside the request, and takes the ID from the courier's call. So "exactly one, and the right one" is the courier's job.

**Why nodes do not sign.** It would remove every time limit below, but one stolen node could then claim to be any workload. X.509 cannot prevent that: name limits apply only to [the host part](https://www.rfc-editor.org/rfc/rfc5280.html) of a URI, not the path.

### What happens when the control plane or the signing is down

| Who checks identity | By what | Core down | No signing in a cell |
|---|---|---|---|
| kermanich's own network path | node key and placement table, no expiry | no limit | **no limit** |
| Programs that accept a password | password without expiry | no limit | **no limit** |
| Programs that check certificates | 24 h, renewed after 12 h | no limit | 12–24 h |
| Google, Azure, other outsiders | 1 h token. The node agent holds a 24 h reserve in memory and hands it out only when renewal fails | no limit | 12–24 h |
| AWS | 6 h session, fetched by the node agent | no limit | 12–30 h |

**When signing stops:**
- **One OpenBao member or courier lost:** nothing changes. In the test the others signed on without one error.
- **Two members lost:** the last one signs on while its courier's login lasts, up to 24 hours. Then the table starts to count.
- **All lost, or all restarted and only one returns:** signing stops at once, because a courier keeps its login only in memory and needs two of three members for a new one. This is **weaker than our first design**, where any single signer was enough after a power loss.

The conflict is solved inside and only stretched outside. **An isolated site that must reach outsiders for longer needs its own OpenBao and couriers, so it must be its own cell.** The reserve has a price: a stolen node keeps outside access for up to a day.

### What a stolen node can do
- Act as the workloads placed on it. It cannot ask for others, sign, or attract workloads, because the control plane sets node labels.
- Once marked lost, it is cut off inside within seconds *(estimate)*. Outside, its tokens work for up to 24 hours and can open AWS sessions of 6 more. Only replacing the signing key ends that sooner, so `revoke Node` offers it. It also lists the passwords to rotate.

### To the clouds
- **AWS:** the node agent exchanges the token at the *regional* endpoint and serves the session at the [container credentials address](https://docs.aws.amazon.com/sdkref/latest/guide/feature-container-credentials.html) that AWS SDKs already support. A self-hosted `Bucket` can use the same address.
- **Google and Azure:** token files in the form their SDKs expect.
- **The issuer is three static files** with public keys. The courier reads the public keys from OpenBao and writes the files; OpenBao itself is never reachable from outside. kermanich pushes them to any web host with a publicly trusted certificate, best outside the installation.

So an installation that **cannot be reached from the internet** is fine while it can push these files out. If even that is forbidden:

| | Way | Limit |
|---|---|---|
| Google | [upload the key set](https://docs.cloud.google.com/iam/docs/workload-identity-federation-with-other-providers) | 8 keys, so 4 cells |
| AWS | [IAM Roles Anywhere](https://docs.aws.amazon.com/rolesanywhere/latest/userguide/trust-model.html): upload the CA, use certificates | [20 sessions a second](https://docs.aws.amazon.com/rolesanywhere/latest/userguide/quotas.html) per region, adjustable |
| Azure | no keyless way found | a client certificate as a `Secret` |

### Keys
- Each cell has one token key and one certificate key, both made inside OpenBao and not exportable. There is no long-lived root: each certificate key signs itself, is valid for six months, and is trusted through the bundle that nodes receive.
- **Rotation runs every 90 days by itself:** make the new key, publish it, read it back from the public address, wait 48 hours, sign with it. OpenBao would sign with a new key at once, so the courier always names the key version or issuer it wants. An old key is removed only when the last credential it signed has expired.
- Every signature is in OpenBao's audit file and in the courier's own log. A signature that only OpenBao has recorded stands out.
- **The broker for kermanich's engines is a second issuer** with its own key (`signing/engine-token`), login and address. Clouds cannot tie a key to certain subjects, so with a shared issuer a stolen workload key could pose as an engine. For the same reason **one cell's key can name any workload of the installation**.
- **One system now holds both the secrets and the signing keys of a cell.** Whoever gets root on a running OpenBao member has both.

### What was tested
OpenBao 2.7.4 on a Mac in Docker, 2026-12-19. The whole list is in [`secret.md`](secret.md#what-was-tested).

| Test | Result |
|---|---|
| Sign a request with one `spiffe://` ID, 24 hours | one URI name, bare ID as common name, verified with OpenSSL. The common name must be kept out of the host names with `exclude_cn_from_sans` |
| ID in another trust domain, a host name, an IP address | refused |
| RS256 token from the transit engine | 621 bytes, signature verified. No cloud has accepted one yet |
| Speed of one member | 3,600 certificates or 2,700 tokens a second; 0.6 and 1.1 ms of CPU each |

So 100,000 copies that all ask again after a long outage need about a minute and a half of one member *(estimate)*. **Not tested:** key rotation, publishing, a SPIFFE library reading these certificates, a real cloud.

### Programs that only understand passwords
The data resource creates one login per identity and grant, and delivers it through the machinery of [`Secret`](secret.md). It does not expire, since expiry would stop programs when the issuer is down. Rotation keeps two logins valid at once, and the login goes with the grant. A type that can check certificates or tokens should prefer them.

## 7. Operations

None of them loses data. Trust domain, issuer and outside issuers are in the root repository, so changing them needs signatures.

| Day | Operation | Effect |
|---|---|---|
| 1 | automatic creation; publish the issuer files | acts, status |
| 1 | `adopt` a cloud role. Reports trust without an exact subject | changes the spec by pull request |
| 2 | `who-can-use`, `what-can-it-do` | reads |
| 2 | `rotate-keys`, also automatic | acts, status |
| 2 | `revoke` a copy, workload or node; `reinstate` | acts, status. Stays until lifted |
| 2 | `replace-signing-key` after a theft: publish new, reissue to healthy nodes in minutes *(estimate)*, drop the old one | acts, status. Copies that cannot be reached lose outside access |
| 2 | `confirm` a held grant | changes the spec |
| 2 | `restore` a deleted identity within 30 days, same namespace only | acts; its old trust works again, shown in the plan |
| 2 | `token`: act as a workload for 10 minutes | opens a session. Own permission, logged |
| 3 | `promote` the built-in identity of a workload to an `Identity` with the same ID, before a rename | changes the spec by pull request |
| 3 | change the trust domain | planned migration with two issuers |

**What `revoke` does:** couriers refuse, the network path closes, data resources drop the login, and AWS roles deny [sessions opened before now](https://docs.aws.amazon.com/IAM/latest/UserGuide/id_roles_use_revoke-sessions.html). That does not stop a stolen token from opening a new session. With the core down, a person's signed order goes straight to the couriers, and cloud policies wait.

**Renaming a workload without `promote`** makes a new identity, and the plan lists every outside trust that breaks.

## 8. Swapping the class

**Live** for where keys live and who signs: add the new key, wait, switch. **A new trust domain is a planned migration:** every cloud role and outsider accepts both issuers before the first copy changes. The plan lists outsiders that a person must ask. IDs stay, only the first part of the name changes.

## 9. When things fail

| What fails | Result |
|---|---|
| Core, Git, or one OpenBao member or courier | no effect on running copies. With the core down, new identities wait |
| Two or all members | list and table in section 6 |
| **Renewal fails** | alarm. **Never a restart, a replacement or "unhealthy"** |
| Issuer address down | outsiders use cached keys, then refuse. No cloud documents for how long |
| A cloud's token service down | AWS sessions last at least 3 more hours; Google and Azure up to the life of their own tokens |
| New grant not visible yet ([IAM is eventually consistent](https://docs.aws.amazon.com/IAM/latest/UserGuide/troubleshoot.html)) | the first start waits until it works. Running copies never wait |
| Node clock wrong | couriers refuse beyond 5 minutes and say so |
| Full power loss | OpenBao unlocks with the TPMs, couriers start from the table on disk, without the core. Two of three members must be back |
| Store lost, only Git left | `Identity` objects keep their IDs. Built-in ones get new IDs; kermanich rewrites its own cloud policies, outsiders must be told |

## 10. What operating this has taught others

| What happened | Source | Decision here |
|---|---|---|
| **AWS, 19–20 Oct 2025.** Token service errors in us-east-1, in two waves. Redshift saw expired credentials on its nodes and tried to replace the machines, while new ones could not start | [AWS](https://aws.amazon.com/message/101925/) | A failed renewal never triggers an action. AWS sessions last 6 hours instead of 1. Regional endpoints |
| **Azure, 2–3 Feb 2026.** A wave of retries after another fault overran the managed identity service for about six hours. Scaling out twice did not help; traffic had to be removed | [second-hand copy of the Azure status page](https://ghoul-ssz.github.io/cloud-historic-uptime/incident/azure-FNJ8-VQZ) | Renewal times are spread, retries back off, couriers serve what expires first. Agents live from the reserve |
| **Azure AD, 15 Mar 2021.** Automation removed a signing key that was marked "retain". Programs stopped trusting valid tokens | [second-hand](https://practical365.com/blog/azure-ad-outage-march-15-2021/) | A key goes only when nothing valid depends on it, computed by the couriers, not by age or a flag |
| **Storm-0558, 2023.** A stolen key for consumer accounts opened company mail, because libraries did not check what a key was for. No logs of the theft were left | [Microsoft](https://www.microsoft.com/en-us/msrc/blog/2023/09/results-of-major-technical-investigations-for-storm-0558-key-acquisition) | Separate issuer for engines, keys that cannot be exported, two logs of every issue |
| **GitHub and AWS, 2023.** Roles that did not check the subject could be taken by any repository, one of them at the UK government. In 2026 GitHub added IDs to its subjects, because recycled names inherited trust | [Datadog](https://securitylabs.datadoghq.com/articles/exploring-github-to-aws-keyless-authentication-flaws/), [GitHub](https://blog.github.com/changelog/2026-04-23-immutable-subject-claims-for-github-actions-oidc-tokens/) | IDs in the subject. Trust is generated with exact subject and audience, never a wildcard |
| **Quotas.** An AWS trust policy has 2,048 characters by default, and one issuer per cluster filled it; Pod Identity removed the issuer from it. Azure allows 20 credentials per identity and built "identity bindings" for larger fleets | [AWS](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html), [Azure](https://learn.microsoft.com/en-us/azure/aks/identity-bindings-concepts) | One issuer per installation, not per cell. One role per identity, so trust has one line |
| **Kubernetes tokens without expiry.** Programs had read them once and kept them. The change to 1 hour needed a hidden extension to 1 year | [KEP-1205](https://github.com/kubernetes/enhancements/tree/master/keps/sig-auth/1205-bound-service-account-tokens), `pkg/serviceaccount/claims.go:45` | Short from the first day, nothing mounted by default. The agent reports programs that do not read a renewed file |
| **Kubernetes nodes could request any audience** for their pods. The check is on by default only since 1.33 | `noderestriction/admission.go:662-724`, `kube_features.go:2131` | Couriers only know audiences from the spec |
| **No way to revoke a certificate in Kubernetes**, open since December 2015 | [#18982](https://github.com/kubernetes/kubernetes/issues/18982) | Removing a table row or a key revokes. No revocation lists inside |
| **Istio's root certificate lived one year**, and its end could stop the whole cluster | [Istio](https://istio.io/blog/2019/root-transition) | No root that people forget. Rotation is routine, every 90 days |
| **Nodes locked out after a long power-off.** SPIRE agents had expired and their join tokens were used up; the fix was manual, per node | [HPE runbook](https://cray-hpe.github.io/docs-csm/en-15/operations/spire/troubleshoot_spire_failing_to_start_on_ncns) | Node keys do not expire |
| **Ten times the latency after moving to Kubernetes.** Credentials lived 15 minutes, and the SDK renewed at 15 minutes left, so it did on every request | [Adevinta](http://varoa.net/kubernetes/migration/latency/dns/java/aws/microservices/2019/10/22/kubernetes-added-a-0-to-my-latency.html) | Programs never get a credential with less than half its life left, and none shorter than an hour |

## 11. Prior art read

| Source | Taken | Different here |
|---|---|---|
| Kubernetes `1218fe6f`: `pkg/serviceaccount/claims.go`, `pkg/kubelet/token/token_manager.go:174`, `plugin/pkg/auth/authorizer/node/node_authorizer.go:267`, `plugin/pkg/admission/noderestriction/admission.go:624` | token bound to copy and node; a node only gets what its copies need | names in the subject become IDs; renewal at 50% of life, not 80% |
| KEP-4317 (pod certificates, stable in 1.37), KEP-740 (external signing), KEP-1393 (discovery), enhancements `c8f520d6` | key made on the node; 24 h with renewal at 12 h; public keys as static files | signing continues without the API server |
| [SPIRE server](https://github.com/spiffe/spire/blob/main/doc/spire_server.md) and [agent](https://github.com/spiffe/spire/blob/main/doc/spire_agent.md) documents | formats, two kinds of node proof, `availability_target` as the idea for the reserve | no database, no registration entries, no guessing the caller |
| [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html) | the agent fetches sessions, once per node | works outside EKS |
| [GKE](https://docs.cloud.google.com/kubernetes-engine/docs/concepts/workload-identity) | direct grants without a service account | two clusters with equal names are the same identity there; never here |
| [AWS role principals](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_elements_principal.html) | a stored name turns into an ID, so a recreated role gets nothing | same for our grants across namespaces |
| [kOps issuer migration](https://kops.sigs.k8s.io/operations/service_account_issuer_migration/) | two issuers in parallel, then 24 hours of waiting | – |
| [AWS's own SPIFFE identities](https://docs.aws.amazon.com/IAM/latest/UserGuide/workload-identity-authenticate-external.html), preview, December 2026 | supports the choice of format | subject is an ID, not a path |
| `openbao` `d4c90227aed1` (v2.7.4): `internal/builtin/logical/pki/cert_util.go:271`, `website/content/docs/secrets/pki/considerations.mdx`, `secrets/identity/identity-token.mdx`, `api/secret/transit.mdx` | PKI and transit engines, run unmodified | no identity tokens, no OpenBao entities per workload |
| Rust crates `aws-lc-rs`, `tss-esapi` (TPM), `spiffe`, checked on crates.io | used as libraries. All released in the last three months, licences fit | – |

## 12. Hardest problems and cost

1. **A stolen cell key.** Replacing it is quick on our side. I found no document that says how fast AWS, Google and Azure forget a removed key, so it must be measured.
2. **Translating grants** without opening holes. Each type ships a small reviewed list of roles, not a general translator.
3. **TPM reality:** firmware faults and replaced mainboards. Re-enrolling a node must be an ordinary operation.
4. **Standby installations** have another trust domain. Their grants must exist before the disaster, and the drill must check them.

**Cost:** about 4,000 lines of Rust for the courier's identity part, the agent part and publishing *(estimate)*, plus the grant lists per type and the outside review, best done together with the rest of the courier.

## 13. Needs from others

- **Core:** permanent workload IDs, kept 30 days after deletion; the placement table as a stream; node labels set only by the core; node enrolment and node keys, which have no design yet.
- **`Pod`:** the `identity` block, `/run/identity` in memory, one socket per Pod, `access` inside `uses`.
- **`NetworkPolicy`:** decide by workload ID, node key and placement, never by an expiring certificate. Block the cloud's metadata address, or workloads can take the node's own role.
- **`Secret`:** OpenBao and the courier, usable without the core's store.
- **Data resources:** `access` with named roles, and a list of the proofs they accept.
- **`Domain`:** the issuer's address and public certificate, and a separate CA, so that a host certificate never passes as an identity.
- **`Telemetry`:** the issue log, and alarms for failed renewals.

## 14. Open questions

1. **Is one cell key allowed to name every workload of the installation?** One issuer per cell would contain a theft, but then every cloud policy needs a line per cell, and Azure stops at 20. *Recommended: one issuer, and a separate installation where that risk is too high.*
2. **Is the 24-hour reserve on nodes acceptable?** *Recommended: yes, with a setting to switch it off.*
3. **Should `uses` create grants on data in the same namespace?** Whoever may change a program can then reach the data next to it. *Recommended: yes, with the guardrail for shared namespaces, and `Secret` always strict.*
4. **README changes.** `Identity` has no class per namespace. `StatefulService` "owns identity" there, but means stable names. "Certificates, internal" should say host names for `Domain` and workloads for `Identity`. *Recommended: adjust all three, and use `access` as the one field name for grants, also in `Secret`.*
