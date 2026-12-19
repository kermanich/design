# Typed persisted commands, the ledger, durable execution, and day-1/2/3 operations

State of facts: 19 Dec 2026. "Code read" means I read the source on that date. Items marked **[rec]** are my recommendation, not a sourced fact. Versions (GitHub releases API): Kubernetes v1.38.0 (16 Dec 2026), Terraform v1.17.3 (2 Dec), Crossplane v2.5.0 (24 Nov), Argo CD v3.6.7 / v3.7.0-rc1 (15-16 Dec), CloudNativePG (CNPG) v1.31.0 (10 Dec), Temporal server v1.33.0, KubeBlocks v1.0.2 (Feb 2026).

## The 10 most decision-relevant findings

1. **The industry converged on "operation as a separate persisted object", but nobody solved its relation to desired state.** Terraform actions "do not affect resource state"; Crossplane Operations force-take field ownership; Argo Rollouts leaves Git pointing at the bad version. Details in section 2.
2. **The best recent precedent for the conflict is 4 days old.** Argo CD merged rollback-aware auto-sync on 15 Dec 2026 (in 3.7 docs, absent from 3.6.0): a rollback is accepted while GitOps stays on, the bad revision is remembered, and sync resumes only on a commit carrying a generated resume code ([commit list](https://github.com/argoproj/argo-cd/commits/master/docs/user-guide/auto_sync.md), [docs](https://github.com/argoproj/argo-cd/blob/master/docs/user-guide/auto_sync.md)). This is a recorded override with an explicit exit condition.
3. **Restore parameters must never live in continuing desired state.** Terraform users restored RDS via `snapshot_identifier`, then the next apply destroyed the restored database; the thread ran 2019-2024 without a clean fix ([thread](https://discuss.hashicorp.com/t/rds-restored-from-snapshot-is-destroyed-on-next-terraform-apply/3693)).
4. **Commands need fencing.** The Oct 2025 AWS us-east-1 outage was a delayed worker applying an old plan after its freshness check had gone stale, then a cleaner deleting the live one ([AWS](https://aws.amazon.com/message/101925/)). Kubernetes leader election explicitly does not provide fencing ([source](https://github.com/kubernetes/client-go/blob/master/tools/leaderelection/leaderelection.go)).
5. **Unknown outcomes are unsolved even in the most mature provider.** In Oct 2026 an AWS provider resource was still lost from state when the create wait failed, leaving an orphan ([#50465](https://github.com/hashicorp/terraform-provider-aws/issues/50465)); the maintainers say Plugin Framework resources have not handled this consistently ([#48551](https://github.com/hashicorp/terraform-provider-aws/issues/48551)).
6. **Durable execution pays off for cloud operations.** Netflix reports deployment failures from transient cloud-operation errors falling from about 4% to 0.0001% after moving to Temporal ([mirror of Netflix post, Dec 2025](https://noise.getoto.net/2025/12/16/how-temporal-powers-reliable-cloud-operations-at-netflix/)).
7. **Replay-style engines carry a permanent versioning tax.** Temporal, Restate and DBOS all need pinning or patching for in-flight code ([Restate](https://docs.restate.dev/services/versioning), [DBOS](https://docs.dbos.dev/architecture)). Bad fit for thousands of machine-converted controllers. **[rec]** Use an explicit journalled state machine owned by the framework.
8. **The ledger should not be the source of truth.** A study of 19 event-sourced systems found schema evolution, projection rebuilds and privacy to be core pains ([Overeem et al.](https://ar5iv.labs.arxiv.org/html/2104.01146)). **[rec]** Current-state store plus ledger, written in one transaction.
9. **Approvals must bind to an exact plan, target and state.** In a first-hand account published Oct 2026, a pipeline planned against staging and applied to production, deleting the database ([AWS Builder Center](https://builder.aws.com/content/3KELWdHHL3tMMbJelnVEs6lsXwR/the-terraform-plan-said-no-changes-then-it-deleted-the-database)).
10. **Neither "rollback" nor "every type has many commands" survives scrutiny.** Terraform does not roll back partial applies ([docs](https://developer.hashicorp.com/terraform/cli/commands/apply)); Google's AIP-136 says declarative-friendly resources usually should not employ custom methods, because declarative tools cannot tell what to do with them ([AIP-136](https://google.aip.dev/136)).

## 1. Precedents: what works and what is painful?

### Takeaway
Separate operation objects work well for visibility, queueing and progress. Annotations and status writes used as command channels work poorly: untyped, unaudited, no result. All systems are weak on conflict with desired state, idempotency and undo.

### Cited Findings

| System | Mechanism | Works | Painful |
|---|---|---|---|
| Terraform actions (introduced 1.14; destroy events added in 1.16, 28 Sep 2026) | Provider-defined `action`; fired by lifecycle event or `-invoke` | Typed config, plannable, `on_failure` = halt/continue/taint | No state effect ([docs](https://developer.hashicorp.com/terraform/language/invoke-actions)); a failed destroy action is not retriable ([1.16 post](https://www.hashicorp.com/en/blog/terraform-116-completes-actions-lifecycles-and-brings-imports-into-child-modules)) |
| Crossplane Operations (alpha: v2.4 docs, and only [`v1alpha1`](https://github.com/crossplane/crossplane/tree/main/apis/ops) on main) | `Operation`, `CronOperation`, `WatchOperation` running function pipelines | Run-once object, retry limit (default 5), list of applied resources | A retry restarts the whole pipeline; force ownership; cannot delete; no rollback ([docs](https://docs.crossplane.io/v2.4/operations/operation/)) |
| KubeBlocks `OpsRequest` | Custom resource that **edits `Cluster.spec`** and tracks progress | Queue per cluster (limit 20), TTL, timeout, stored last configuration | If the head op fails, all queued ops are cancelled ([queue code](https://github.com/apecloud/kubeblocks/blob/main/pkg/operations/queue_util.go)); `cancel` only for the two scaling types ([types](https://github.com/apecloud/kubeblocks/blob/main/apis/operations/v1alpha1/opsrequest_types.go)) |
| CNPG | `kubectl cnpg promote` writes `status.targetPrimary`; fencing is a JSON annotation | Simple; optimistic lock on promote | Intent hidden in status/annotations ([promote code](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/internal/cmd/plugin/promote/promote.go), [fencing](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/fencing.md)) |
| Strimzi `KafkaRebalance` | Proposal → `ProposalReady` → approve annotation → run | Best preview/approve flow found | The plan may be recomputed after approval, so approval does not bind to what runs ([docs](https://github.com/strimzi/strimzi-kafka-operator/blob/main/documentation/modules/cruise-control/proc-approving-optimization-proposal.adoc)) |
| Kubernetes EvictionRequest (alpha, off by default) | Requester objects with intent `Eviction`/`Withdrawn`; controller merges them; responders heartbeat | Many requesters, cooperative, cancellable by withdrawal | Proposed March 2024, alpha only since 1.37 (KEP metadata says 1.38; code says 1.37); making workloads respond is a non-goal ([KEP](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/4563-eviction-request-api/README.md), [gate in 1.38](https://github.com/kubernetes/kubernetes/blob/v1.38.0/pkg/features/kube_features.go)) |
| Azure Resource Manager | POST action, 202, status URL, `Retry-After` | Uniform polling, percent complete | Tracking needs resource-group permission, not just resource permission ([docs](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations)) |
| Google AIP-151 | Typed response plus typed metadata; `ABORTED` on disallowed parallel op | Clean contract | Operations may expire (about 30 days is the rule of thumb), so they are not an audit record ([AIP-151](https://google.aip.dev/151)) |
| AWS Systems Manager Automation | Documents with approve, assert, branch, pause, `onCancel`, `isCritical` | Richest step vocabulary; asserts on Azure and GCP too | Steps default to 1 attempt; cancel path limited to two minutes ([docs](https://docs.aws.amazon.com/systems-manager/latest/userguide/automation-actions.html)) |
| Juju actions | Operation → per-unit task, parameters and results retrievable | Stored history ([docs](https://documentation.ubuntu.com/juju/3.6/howto/manage-actions)) | Historic bugs of lost results ([bug](https://bugs.launchpad.net/bugs/1729880)) |
| Nomad actions | Named command in a running task | Cheap, discoverable | Untyped shell command ([docs](https://developer.hashicorp.com/nomad/docs/job-specification/action)) |

### Inferences
- A command needs its own object: input, plan, approval, steps, result, terminal state. Never an annotation.
- EvictionRequest's *withdrawable intent from several requesters* fits drain and maintenance better than a one-shot `drain` call.

### Gaps
- Argo Workflows, Ansible, Salt, Rundeck and kubectl plugins were not examined in depth. Persistence of Nomad action output is unverified.

## 2. How should commands interact with desired state?

### Takeaway
**[rec]** Classify each command by what it changes. Intent changes go *through* the spec. Pure actuation never touches it. Lineage changes create a new resource plus a proposed cutover patch. Any divergence from an external source is a recorded, expiring override.

### Cited Findings
- Kubernetes conventions: spec fields "represent the desired state, not actions intended to yield the desired state"; behaviour is level-based, so intermediate values may be skipped ([API conventions](https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md)). A command is an edge and must therefore be persisted separately.
- Scale: with an autoscaler, users are told to remove `spec.replicas` from manifests; careless removal causes a one-time drop to 1 replica ([docs](https://kubernetes.io/docs/concepts/workloads/autoscaling/horizontal-pod-autoscale/)).
- Rollback: after an automatic Rollouts rollback the cluster runs N while Git and the live object say N+1, shown as "Degraded" ([FAQ](https://github.com/argoproj/argo-rollouts/blob/master/docs/FAQ.md)). By default Argo CD rejects a rollback while auto-sync is on, because the next sync would redeploy the bad version ([docs](https://github.com/argoproj/argo-cd/blob/master/docs/user-guide/auto_sync.md)).
- Restore creates a new thing: Aurora point-in-time restore makes a new cluster, and via API the writer instance must be created separately ([AWS](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/aurora-pitr.html)); CNPG recovery is not in-place ([docs](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/recovery.md)). Percona does offer in-place restore, documented as destructive ([docs](https://docs.percona.com/percona-operator-for-postgresql/3.1.0/backups-pitr-inplace.html)).
- KubeBlocks detects supersession: if the cluster spec no longer matches the op's target, the op becomes `Aborted` ([code](https://github.com/apecloud/kubeblocks/blob/main/pkg/operations/vertical_scaling.go)).
- Out-of-band change is normal: 48% do it in production several times a week ([Firefly 2026](https://www.firefly.ai/blog/the-agentic-era-widened-iacs-maturity-gap-our-2026-research-proves-it); vendor survey, sample size not on page).

### Inferences: recommended rules **[rec]**

| Class | Examples | Effect on spec | Completion |
|---|---|---|---|
| **A. Intent** | scale, resize, upgrade, rollback to revision | Command is a typed, validated *spec transition*; normal reconcile does the work | Observed generation converged, or `Superseded` |
| **B. Actuation** | restart, failover, backup now, rotate, reindex | None. Schema rule: what B changes must be *status* (e.g. current primary), never a required spec field | Journal finished |
| **C. Lineage** | restore, clone, migrate, blue/green major upgrade | Creates a new resource with immutable `origin`; emits a **proposed patch** to repoint consumers | Cutover approved and old resource retained or retired |
| **D. Maintenance claim** | drain, cordon, pause, fence, incident override | Expiring claim object with requester and reason; several may coexist | Withdrawn or expired |
| **E. Session** | exec, port-forward, debug shell | None | Audited, never replayed |

1. One source of desired state: the spec. A command may never leave a lasting divergence that is not visible as a typed object.
2. Each command type declares a static *effect mask*: fields written, things created/deleted, downtime, undo kind, cancellation points. Reject at registration if a B command writes spec.
3. Field ownership applies to commands. If Git/IaC owns a field, the caller picks: **propose** (emit patch or pull request; default), **override** (class D claim with expiry and resume condition, as Argo CD now does), or **reject**. Never silent force, as Crossplane does.
4. If the owner writes a conflicting value mid-flight, the command ends `Superseded`. It does not fight.
5. `origin` (restore source, import id, snapshot) is create-only. Later removal or change is ignored or rejected, never a replacement.
6. A field with a delegated owner (autoscaler) is declared as delegated, with bounds, not omitted.
7. Keep commands few. A type author must state why a spec field cannot express the verb (the AIP-136 test).

### Gaps
- No system found implements all these classes; rules 2 and 5 are untested design proposals. Argo CD 3.7 is only a release candidate.

## 3. Durable execution: how much belongs in the controller runtime?

### Takeaway
**[rec]** Build a small journalled step engine into the runtime, mandatory for every external mutation, with intent-before-call, persisted tokens, epochs and an explicit `Unknown` outcome. Do not build or embed a general replay workflow engine for controllers.

### Cited Findings
**Engines**
- DBOS is the closest model: a library over Postgres, one write per step plus two per workflow; interrupted steps rerun, so steps must be idempotent ([docs](https://docs.dbos.dev/architecture)). A Rust version exists at 0.7.0 ([repo](https://github.com/dbos-inc/dbos-transact-rust)).
- Restate allows at most one writing handler per object key, others queue ([docs](https://docs.restate.dev/foundations/services)): exactly the per-resource concurrency needed. Its code change hazard is a journal mismatch error; long handlers force keeping old deployments ([docs](https://docs.restate.dev/services/versioning)). Rust SDK 0.14.0 ([repo](https://github.com/restatedev/sdk-rust)).
- Temporal: hard limit of 51,200 events or 50 MB per execution ([docs](https://docs.temporal.io/workflow-execution/limits)); Worker Versioning is GA and pins runs to worker versions ([blog](https://temporal.io/blog/ga-worker-versioning-public-preview-upgrade-on-continue-as-new)); Rust SDK GA in Sept 2026 ([blog](https://temporal.io/blog/build-durable-applications-rust-temporal-rust-sdk-now-generally-available)).
- Netflix lessons: losing instance-local state was the original flaw; the homegrown saga/rollback framework was not widely adopted; retries forced idempotency and fixed bugs ([mirror](https://noise.getoto.net/2025/12/16/how-temporal-powers-reliable-cloud-operations-at-netflix/)).

**Idempotency offered by clouds**
- EC2: some calls idempotent by default, others take a `ClientToken` (64 ASCII chars, regional or zonal); reuse with changed parameters gives `IdempotentParameterMismatch` ([AWS](https://docs.aws.amazon.com/ec2/latest/devguide/ec2-api-idempotency.html)).
- AWS Cloud Control: client token on create/update/delete, one operation per resource at a time, partial failure possible, no rollback ([AWS](https://docs.aws.amazon.com/cloudcontrolapi/latest/userguide/resource-operations.html)).
- Azure guidelines: all operations must be idempotent; repeatability headers are a "should", with a minimum tracked window of only 5 minutes; status kept at least 24 hours ([guidelines](https://github.com/microsoft/api-guidelines/blob/vNext/azure/Guidelines.md)).
- Google AIP-155: optional `request_id`; server picks retention; may return current state instead of the original response ([AIP-155](https://google.aip.dev/155)).

**Ambiguous creates**
- Crossplane writes pending/succeeded/failed annotations around create and *stops* with "cannot determine creation result" when a crash leaves the answer unknown; a human must inspect using the timestamp ([docs](https://docs.crossplane.io/v2.3/managed-resources/managed-resources/), [PR 283](https://github.com/crossplane/crossplane-runtime/pull/283)).

### Inferences: minimum runtime contract **[rec]**
- **Journal record per step:** operation id, step name and version, input hash, idempotency token, epoch, attempt, cloud request id, outcome `Succeeded | Failed(retryable?) | Unknown`. Commit the intent *before* the call.
- **Unknown resolution order, declared per API call:** (1) retry with same token if inside the documented window; (2) look up by deterministic name; (3) look up by an ownership tag holding the operation id; (4) poll the stored cloud operation id; (5) stop and ask. Never blind-recreate. Short token windows mean tokens alone cannot cover a controller outage.
- **Save identity as soon as it is known**, before waiting for readiness. This removes the #50465 bug class by construction.
- **Fencing:** every store write is conditional on the shard epoch. Cloud APIs generally take no fencing token, so also re-check the epoch immediately before each call, bound call time below the lease, use ETag/If-Match where available, and make cleanup steps re-read "is this the live one?" at delete time.
- **Versioning:** steps are data (a typed enum), not replayed code. An in-flight operation records its controller version; an upgrade must either accept the stored step or finish on the old plugin version. Cap operation length; split long ones.
- **Cancellation** is a request honoured at declared points; past the point of no return the API says so.
- **Compensation** is opt-in per step. Default on failure is stop, report, offer fix-forward.
- **Events speed things up; they are not correctness.** Keep periodic re-observation for missed events and out-of-band changes.
- Cross-resource runbooks (region failover, fleet upgrade) are a later composite type on the same journal. Temporal is an option there, not a bootstrap dependency.

### Gaps
- Actual AWS token lifetimes vary by service; no general figure found. How many provider resources mishandle create timeouts is unknown.

## 4. What should the ledger be?

### Takeaway
**[rec]** An append-only record committed in the same transaction as state, tamper-evident and externally anchored. It is neither the event source nor a best-effort log.

### Cited Findings
- **Event sourcing:** in the Overeem study, 10 of 25 engineers called projection rebuilds slow, 13 of 25 found the mental shift hard, and retaining everything conflicts with deletion duties. Advice: start with versioned events and weak schema, later upcast ([paper](https://ar5iv.labs.arxiv.org/html/2104.01146)).
- **Kubernetes gaps:** no audit policy file means nothing is logged; the webhook backend defaults to `batch` and *drops events* on buffer overflow; records are per request ([audit docs](https://kubernetes.io/docs/tasks/debug/debug-cluster/audit/)). API-server compaction defaults to 5 minutes and Events last 1 hour ([flags](https://kubernetes.io/docs/reference/command-line-tools-reference/kube-apiserver/)). So there is no durable who/why/before/after.
- **Controller-made changes are a blind spot.** Crossplane added provider change logs because drift correction changes infrastructure with no user action; still alpha, optional per provider, emitted to pod logs ([docs](https://docs.crossplane.io/v2.4/guides/change-logs/)).
- **HCP Terraform** keeps 14 days of audit trails, and that API is not available in Terraform Enterprise ([docs](https://developer.hashicorp.com/terraform/cloud-docs/api-docs/audit-trails)).
- **Regulation:** the EU's DORA technical standard, Art. 17, requires independence of approvers from requesters and implementers, documented purpose, scope, timeline and expected outcome, fall-back procedures, and after-the-fact approval of emergency changes ([text](https://advisera.com/cdr-2024-1774/ict-change-management/)). SOC 2 CC8.1 is the change-management criterion; only secondary sources checked ([overview](https://sprinto.com/blog/soc-2-change-management/)).
- **Tamper evidence:** CloudTrail is the simple proven pattern: hourly digest files with SHA-256 hashes, RSA-signed, each carrying the previous digest's signature ([AWS](https://docs.aws.amazon.com/awscloudtrail/latest/userguide/cloudtrail-log-file-validation-intro.html)). Tessera v1.0.4 (Jul 2026) is a Go library for tile-based Merkle logs with witness support and AWS/GCP/POSIX storage ([repo](https://github.com/transparency-dev/tessera)); Trillian v1 is in maintenance mode ([repo](https://github.com/google/trillian)).
- **Dedicated ledger databases are a risk.** Amazon QLDB ended support 31 Jul 2025; AWS steered users to Aurora PostgreSQL ([InfoQ](https://www.infoq.com/news/2024/07/aws-kill-qldb), [AWS](https://aws.amazon.com/blogs/database/migrate-an-amazon-qldb-ledger-to-amazon-aurora-postgresql/)), without cryptographic verifiability. immudb is under the Business Source License ([licence](https://github.com/codenotary/immudb/blob/master/LICENSE)).
- **Crypto-shredding** stops future reads of retained ciphertext, not past copies ([practitioner post](https://dev.to/norbertrosenwinkel/you-cant-delete-an-event-gdpr-says-you-must-crypto-shredding-is-the-truce-26ak)).

### Inferences **[rec]**
- **Three data sets, one commit:** current state with revisions; operation journal (hot, compactable after completion); ledger (permanent). Never rebuild state from the ledger; do retain spec revisions, which gives diff, blame and "revert to revision".
- **Ledger entry:** actor and delegation chain (human → agent → controller), authorisation decision, reason and ticket, plan hash, approvals, resource UID, before/after field diff, cause id linking spec change → operation → cloud request id, result. Controller-initiated drift fixes get the same entry.
- **Privacy:** store hashes plus references. Put payloads in separately encrypted, deletable blobs; pseudonymous actor ids; never secret values, only version references.
- **Integrity:** hash chain per namespace-tree shard, periodic signed checkpoint, export to write-once storage in *another* account. Adopt the open tile format later, so evidence outlives the product.
- A mutation that cannot write its ledger entry must fail (the `blocking-strict` idea as default).

### Gaps
- No benchmark found for ledger volume at fleet scale. Compare with DBOS's claimed rule of thumb, about 1,000 steps per second per Postgres vCPU.

## 5. Safety: protection, preview, approval, concurrency, rollback

### Takeaway
The incidents below came from wrong targets, stale state, hidden defaults and unbounded selectors, not from a missing "are you sure?". Guards must check inputs and blast radius.

### Cited Findings

| Incident | Mechanism | Lesson |
|---|---|---|
| Atlassian, Apr 2022: 883 sites, 775 customers, up to 14 days | Delete API accepted site or app ids with no warning; review looked at the endpoint, not the ids ([review](https://www.atlassian.com/blog/atlassian-engineering/post-incident-review-april-2022-outage)) | Typed ids, show resolved targets, mandatory soft delete |
| Google/UniSuper, 2024 | A blank parameter got a hidden one-year term; then deletion without notice ([Google](https://cloud.google.com/blog/products/infrastructure/details-of-google-cloud-gcve-incident/)) | No silent defaults for expiry; surface scheduled deletion |
| Course platform, Feb 2026 | Old state file, then an AI agent ran `terraform destroy`; automated snapshots went too; about 24 h to recover ([account](https://aishippingblog.com/p/how-i-dropped-our-production-database)) | Protection outside the tool's reach; backups in a separate lifecycle |
| Custom operator, SREcon22 | Nil selector matched all services and deleted them in a 2K-node cluster ([slides](https://usenix.org/system/files/srecon22apac_slides_ding.pdf)) | Empty selector = error; rate-limit risky mutations |
| InfluxDB Cloud | Name collision in GitOps replaced the core workload; retained volumes meant no data loss; just under 6 h ([post](https://www.influxdata.com/blog/deleting-production-steps-how-fix-it)) | Retain by default; detect shared ownership; reverting the commit would have made it worse |

- Terraform saved plans are treated as approval ([docs](https://developer.hashicorp.com/terraform/cli/commands/apply)) and rejected as stale if the state serial moved ([code](https://github.com/hashicorp/terraform/blob/main/internal/backend/local/backend_local.go)). That check covers state, not real-world drift since planning.
- Crossplane `Usage` (beta) blocks deletion with a reason ([docs](https://docs.crossplane.io/v2.4/managed-resources/usages/)). Azure locks cover only control-plane calls and have surprising effects on POSTs ([docs](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/lock-resources)).
- Infrastructure rollback is partial at best: EKS version rollback gives a 7-day window, one minor version, no add-ons or managed node groups, and a forced path with no guarantee ([AWS](https://docs.aws.amazon.com/eks/latest/userguide/rollback-cluster.html)).

### Inferences **[rec]**
- **Two-phase by default for destructive effects:** `plan` resolves exact targets, calls, estimated downtime and undo kind → hash → approval signs (hash, resource UIDs, revisions, environment, expiry) → execution re-plans and aborts if the hash differs. Strimzi's recompute-after-approve is the anti-pattern.
- **Honest preview levels:** `exact`, `estimated` or `unavailable`, declared per command.
- **Blast-radius budget on the namespace tree:** maximum concurrent disruptions and deletes per window, consumed by commands *and* reconcilers; breaching it pauses and pages. Applies equally to AI agents.
- **Deletion:** protected flag on stateful types by default, soft delete with a visible expiry, data retained unless a separate purge command is approved by a second person.
- **Concurrency:** one mutating operation per resource through a single-writer queue. Reconcile keeps observing but holds writes only for fields in the operation's effect mask, not a whole-object pause. Emergency commands may pre-empt at a declared safe point.
- **Undo kinds:** `inverse`, `compensating`, `forward-only`, `irreversible`. Drop the generic word "rollback": spec can be reverted; data and side effects cannot.

## 6. Catalogue of operations

### Takeaway
Worst served today: adopting existing estates, restore with cutover, coordinated upgrades, drain of awkward workloads, tested disaster recovery, and provable evidence.

### Cited Findings and classification
Class letters refer to section 2. "Pain" is sourced where linked; otherwise it is my judgement.

| Phase | Operation | Class | Served today | Pain |
|---|---|---|---|---|
| 1 | Bootstrap, self-host | A | Poor | Chicken-and-egg; keep the minimal store self-contained |
| 1 | Adopt/import; move/re-parent | C (`origin`) / A | **Poor** | Retrofitting manual estates is the top IaC blocker ([Firefly](https://www.firefly.ai/blog/the-agentic-era-widened-iacs-maturity-gap-our-2026-research-proves-it)); Terraform allowed `import` blocks in child modules only in 1.16 |
| 2 | Scale, resize | A | Good / fair | Autoscaler versus manifest ownership |
| 2 | Deploy, pause, promote, abort | A + D | Good | Git disagreement |
| 2 | Restart | B | Good | Usually an untyped annotation |
| 2 | Version upgrade, patching | A or C | **Poor** | Skew rules, add-ons separate, narrow rollback window ([EKS](https://docs.aws.amazon.com/eks/latest/userguide/rollback-cluster.html)) |
| 2 | Rotate secrets/certificates/keys | B | Fair | Needs an overlap phase and consumer acknowledgement |
| 2 | Backup now; verify backup | B | Fair / **poor** | Restore tests rarely automated |
| 2 | Restore, clone, point-in-time | C | **Poor** | Replacement trap; consumer repointing |
| 2 | Failover/switchover | B | Fair | Primary identity must be status |
| 2 | Node drain, maintenance | D | **Poor** | Budgets block single-replica apps; some admins ignore them ([KEP-4563](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/4563-eviction-request-api/README.md)); node lifecycle conditions still alpha ([KEP-5683](https://www.kubernetes.dev/resources/keps/5683/)) |
| 2 | Drift: accept, revert, ignore | A | **Poor** | 35% tie drift to multiple costly incidents; 1 in 5 have no process (Firefly) |
| 2 | Debug, exec | E | Good | Weak evidence trail |
| 2 | Cost: right-size, stop/start | A / B | Fair | Needs delegated field ownership |
| 2 | Incident freeze, override | D | Poor | Ad hoc annotations, forgotten |
| 2 | Stuck-operation repair (adopt, forget, retry, mark resolved) | B | **Poor** | State surgery; see #50465 and Crossplane pending state |
| 3 | Migrate provider/region/engine | C | **Poor** | Dual-run, data sync, cutover, retire |
| 3 | Disaster recovery, region switch | Runbook | **Poor** | Only 11% have tested, validated recovery; 29% never test (Firefly). AWS Region switch has approval steps, but a decline does not undo completed steps ([AWS](https://docs.aws.amazon.com/r53recovery/latest/dg/manual-approval-block.html)) |
| 3 | Control-plane recovery, credential compromise | Runbook | Poor | Must work while the control plane is down |
| 3 | API/schema version deprecation | A | Fair | Stored objects outlive controllers |
| 3 | Decommission, purge, legal hold | C | Poor | Soft delete, retained data, proof of deletion |
| 3 | Evidence export, access review | query | **Poor** | Short retention, no cause chain |

### Inferences **[rec]**
- First set to prove the model on one type (`PostgresDatabase`): scale (A), failover (B), restore (C), maintenance claim (D), adopt (C) and stuck-operation repair (B). It exercises every hard rule.
- Make restore-verification and recovery drills scheduled operations whose ledger entries *are* the compliance evidence.

### Gaps
- No neutral (non-vendor) 2026 survey ranking day-2 pains was found; Firefly sells in this market. Cost, secret rotation and legal-hold rows rest on judgement.

## 7. Where the evidence contradicts the original idea

### Takeaway
Typed persisted commands are sound; four assumptions need correcting.

### Inferences
1. **"Commands on every resource"** → few, classified, and justified; many verbs should be spec fields.
2. **"Ledger" as possible source of truth** → no. Transactional companion record.
3. **"Fully event-driven"** → streaming for latency, but level-based re-observation stays mandatory; only commands are true edges.
4. **Cheap-model conversion of provider code into controllers** → the idempotency and timeout handling being converted is itself inconsistent (finding 5). The framework must own journal, tokens, identity capture and unknown-outcome handling; converted code supplies only typed API calls plus a declared probe per call.

### Gaps
- No evidence found, for or against, on automated provider-to-Rust conversion quality.
