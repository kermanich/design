# Kubernetes control plane as a design precedent

Facts as of 19 Dec 2026. Current releases: [Kubernetes v1.38.0 (16 Dec 2026)](https://github.com/kubernetes/kubernetes/releases/tag/v1.38.0), [etcd v3.7.5 (16 Dec 2026)](https://github.com/etcd-io/etcd/releases/tag/v3.7.5), [kcp v0.34.1 (9 Dec 2026)](https://github.com/kcp-dev/kcp/releases/tag/v0.34.1). Maturity is taken from feature gates in source where possible, because KEP metadata sometimes runs ahead of the code (noted where it does). "Implication" lines are my inference, not sourced fact.

## Ten most decision-relevant findings

1. **An event may trigger work; it must never be the state.** Kubernetes tried event-sourced node state (Evented PLEG), reverted it after it broke static pods, and in July 2026 (v1.37) reduced it to a "best-effort latency hint" that requests a fresh read. The redesign explicitly rejects replacing the periodic relist. [KEP-3386](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/3386-kubelet-evented-pleg/README.md). This is the strongest evidence against a *purely* event-driven node or controller.
2. **The premise "list/watch polling" is out of date.** Kubernetes watch is already a server-push stream, and initial state now arrives on the same stream: WatchList went GA and locked-on in v1.38 ([changelog, #144195](https://github.com/kubernetes/kubernetes/pull/144195)). Bidi gRPC gains flow control, acks, dynamic subscriptions and session fencing, not "push instead of poll".
3. **Slow consumers, not transport, break watch at scale.** Until v1.38 a lagging watcher was force-closed, reconnected with a bigger gap, and looped into collapse. The fix is a per-watcher position with catch-up from shared history on the same connection. [KEP-6268](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/6268-watch-cache-stall-resume/README.md).
4. **Definitions scoped to a subtree are the riskiest schema idea in the plan.** Kubernetes refused namespaced CRDs in 2018 for five concrete reasons ([#65551 comment](https://github.com/kubernetes/kubernetes/issues/65551#issuecomment-400909534)). kcp solved most of them, but with explicit export/bind plus a type identity hash, not tree inheritance.
5. **Type count is a first-class scaling axis.** Crossplane measured about 4 MiB RSS per CRD in 2022 and still documents about 3 MiB in v2.4. Roughly 2,000 cloud types is therefore 6–8 GiB of API server memory before any object exists. [Upbound](https://www.upbound.io/blog/scaling-kubernetes-to-thousands-of-crds), [Crossplane v2.4](https://docs.crossplane.io/v2.4/guides/disabling-unused-managed-resources/).
6. **Per-tenant controllers and informers do not scale; per-shard, tenant-keyed ones do.** kcp cut an empty workspace from about 9.8 to 3.1 MiB by running one garbage collector per shard instead of one per workspace. [kcp load test, Sep 2026](https://github.com/kcp-dev/kcp/blob/main/docs/content/developers/investigations/loadtest-report-sep-2026.md).
7. **AWS and Google both kept the etcd API and replaced what is underneath.** EKS moved consensus to an internal journal, put BoltDB on tmpfs and split keys by type. GKE implemented the etcd API on Spanner. Copy the contract (ordered revisions, CAS, resumable watch) and make the engine replaceable. [AWS](https://aws.amazon.com/blogs/containers/under-the-hood-amazon-eks-ultra-scale-clusters), [Google](https://cloud.google.com/blog/products/containers-kubernetes/gke-65k-nodes-and-counting).
8. **Field ownership is worth having; its Kubernetes encoding is not.** `managedFields` can be up to 60% of an object, and its tracking was over half of write-path allocations. [KEP-5958](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5958-client-opt-out-managedfields/README.md), [#142223](https://github.com/kubernetes/kubernetes/issues/142223).
9. **Put policy and conversion in process.** Admission webhooks force a choice between availability and enforcement. CEL replacements are GA (validating v1.30, mutating v1.36). kcp dropped conversion webhooks entirely. [KEP-3488](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/3488-cel-admission-control/README.md), [kcp](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/apis/api-conversion.md).
10. **Controllers need read-your-writes fencing from day one.** Stale caches have been a known safety bug since 2018. Kubernetes only made resource versions officially comparable in v1.35, and added per-controller staleness gates in v1.36. [#59848](https://github.com/kubernetes/kubernetes/issues/59848), [KEP-5647](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5647-stale-controller-handling/README.md), [source](https://github.com/kubernetes/kubernetes/blob/master/pkg/features/kube_features.go).

## API machinery: what to copy, what was a mistake

### Takeaway
Copy spec/status, optimistic concurrency, conditions and level-based semantics. Change field ownership, deletion, references and extension points: each is a documented pain point with a known better shape.

### Cited Findings

**Copy**

- **Spec/status split with level-based semantics.** If a value goes 2→5→3, the system need not "touch base" at 5. Spec fields must be declarative, not actions. PUT/POST must ignore `status`, so a `/status` subresource is required. [API conventions](https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md). Founding principles add that status must be 100% reconstructable by observation, and that edge-triggered behaviour must be only an optimisation. [Principles](https://github.com/kubernetes/design-proposals-archive/blob/main/architecture/principles.md)
  - Implication: this conflicts with using a command ledger as the source of truth. Commands may be persisted and typed, but current state must be recoverable by observing the cloud or node, not by replaying the ledger.
- **`generation` / `observedGeneration`.** Available per object and per condition, so readers can tell when a status is out of date. [API conventions](https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md)
  - Implication: make it mandatory and server-enforced.
- **Conditions instead of `phase`.** `phase` is deprecated: it was a state-machine enum, and adding enum values breaks clients. [API conventions](https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api-conventions.md)
- **Optimistic concurrency.** `resourceVersion` was "opaque" for a decade, then officially became a comparable integer per resource type in v1.35 ([KEP-5504](https://github.com/kubernetes/enhancements/tree/master/keps/sig-api-machinery/5504-comparable-resource-version)). Versions of a Pod and a Deployment still cannot be compared. [API concepts](https://kubernetes.io/docs/reference/using-api/api-concepts/)
  - Implication: expose a typed `(shard, revision)` from the start. Opacity cost years and blocked staleness detection.

**Change**

- **Server-side apply (GA v1.22).** An apply conflict fails, but a plain update silently takes the field. List merging depends on schema markers, and changing a list between `atomic` and `map` has ownership side effects. [SSA docs](https://kubernetes.io/docs/reference/using-api/server-side-apply/)
  - Cost: a 10 KB Pod patch allocated over 1 MB, and managedFields/SSA work was over half of it. Two releases of work cut the allocation factor from about 152x to 54–58x. [KEP-6404](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/6404-apiserver-write-throughput/README.md), [#142228](https://github.com/kubernetes/kubernetes/issues/142228)
  - Opt-out of receiving managedFields is only alpha in v1.38. [source](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/features/kube_features.go)
  - Implication: keep per-field ownership, store it beside the object as a compact field-ID bitmap, return it only on request, and make *every* write owner-aware. Typed schemas with stable field numbers make this cheap.
- **Finalizers.** They turn deletion into a distributed protocol with no timeout or owner. Docs tell users not to strip them by hand because cleanup may be skipped. [Finalizers](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/). Namespaces stuck in `Terminating` became a landmark complaint. [#60807](https://github.com/kubernetes/kubernetes/issues/60807)
  - Implication: keep the mechanism (cloud deletion is asynchronous), but register each finalizer to a live controller identity with a deadline, visible blocking reason and an audited "orphan" command.
- **Namespace deletion order was "semi-random"**, so Pods could outlive their NetworkPolicies. Ordered deletion reached GA in v1.34. [KEP-5080](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5080-ordered-namespace-deletion/README.md)
  - Implication: with a tree and real cloud resources, deletion must follow the dependency graph in reverse, as Terraform does.
- **ownerReferences and GC.** Cross-namespace owners are disallowed; an invalid one is treated as absent, so the dependent *can be deleted*. [Owners docs](https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/). References hold `kind`, which is ambiguous and needs discovery calls to resolve. [KEP-2336](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/2336-OwnerReference-resource-field/README.md). During version skew, partial discovery could block namespace deletion or collect objects by mistake. [KEP-4020](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/4020-unknown-version-interoperability-proxy/README.md)
  - Implication: reference by UID plus type identity. "Unknown owner" must mean "wait", never "delete". Define ancestor-owner rules for the tree explicitly.
- **Admission webhooks.** Webhooks fail closed (cluster unavailable) or open (policy unenforced), and add a hop. [KEP-3488](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/3488-cel-admission-control/README.md). They can deadlock their own recovery. [Webhook good practices](https://kubernetes.io/docs/concepts/cluster-administration/admission-webhooks-good-practices/)
  - Fix: ValidatingAdmissionPolicy GA v1.30, MutatingAdmissionPolicy GA v1.36. [KEP-3962](https://github.com/kubernetes/enhancements/tree/master/keps/sig-api-machinery/3962-mutating-admission-policies)
  - Remaining gaps: policies stored as API objects are inactive at bootstrap and can be deleted by whoever they constrain. File-based policy is beta in v1.37. [KEP-5793](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5793-manifest-based-admission-control-config/README.md)
  - Implication: no synchronous third-party call on the write path. Use sandboxed, cost-bounded expressions, set at an ancestor namespace and immutable to descendants. Do external checks asynchronously as a gate before actuation.
- **Aggregated API servers.** They offer custom storage and logic but must answer discovery within five seconds. [Aggregation docs](https://kubernetes.io/docs/concepts/extend-kubernetes/api-extension/apiserver-aggregation/)
  - Implication: drop them. Offer computed, read-only views served by the core instead.
- **Subresources as commands.** Kubernetes is moving from fire-and-forget calls to persisted requests: the `EvictionRequest` API, for coordinated graceful eviction, is alpha since v1.37. [source](https://github.com/kubernetes/kubernetes/blob/master/pkg/features/kube_features.go)
  - Implication: this supports typed, persisted commands, provided they are objects with their own status and idempotency key.

### Gaps
- No survey ranks these pain points; the evidence is KEPs and issues written by maintainers.

## Resource definitions: scope, versioning and count

### Takeaway
Tree-scoped definitions are feasible only if a type has an identity beyond its name, and if compiled schemas are shared by content hash. Both are solved in kcp, not in Kubernetes.

### Cited Findings

- **Why CRDs are cluster-scoped.** Reasons given in 2018: listing across all namespaces becomes meaningless for non-uniform types; discovery grows as namespaces × types; GC needs watches per namespace per type; group/version/kind no longer identifies a schema; naming conflicts appear. [#65551](https://github.com/kubernetes/kubernetes/issues/65551#issuecomment-400909534). A 2019 request was closed as "a fundamental change to the kubernetes type system". [#83413](https://github.com/kubernetes/kubernetes/issues/83413)
- **kcp's answer.** Immutable `APIResourceSchema` objects are exported by `APIExport` and consumed through `APIBinding`. Providers may define the same group/resource/version "without interference", because an identity hash distinguishes them. [kcp: exporting APIs](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/apis/exporting-apis.md). New workspaces get default bindings from their *type*, not from their parent. [WorkspaceType CRD](https://github.com/kcp-dev/kcp/blob/main/config/crds/tenancy.kcp.io_workspacetypes.yaml)
- **Version conversion.** Webhook conversion puts a third-party service on every cross-version read and write. An old version cannot be dropped until all stored data is rewritten and `status.storedVersions` is cleaned. [CRD versioning](https://kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definition-versioning/). In-tree storage migration only reached GA in v1.37 ([KEP-4192](https://github.com/kubernetes/enhancements/tree/master/keps/sig-api-machinery/4192-svm-in-tree)), and v1.38 still fixed a bug that dropped stored versions after a *failed* migration. [#143103](https://github.com/kubernetes/kubernetes/pull/143103)
  - kcp does not support conversion webhooks; it uses declarative field mappings with CEL (alpha). [kcp: API conversion](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/apis/api-conversion.md)
- **Count scaling.** Each CRD change once re-serialised the merged OpenAPI document (made lazy in v1.23). Each CRD version had its own etcd client, with its own connections and logger. [Upbound](https://www.upbound.io/blog/scaling-kubernetes-to-thousands-of-crds). Installing a large provider could leave the API unresponsive for up to an hour; provider-aws alone had 900+ CRDs. [Crossplane](https://blog.crossplane.io/crd-scaling-provider-families/)
  - The workaround is not loading types: Crossplane v2 keeps inactive definitions out of the API server (197 inactive ≈ 20 MiB versus about 600 MiB active). [Crossplane v2.4](https://docs.crossplane.io/v2.4/guides/disabling-unused-managed-resources/)
  - SIG Scalability's threshold table covers "builtin resource types" and lists no CRD count. [Thresholds](https://github.com/kubernetes/community/blob/master/sig-scalability/configs-and-limits/thresholds.md)
- **Tightening validation.** Without ratcheting, a stricter rule breaks updates to existing objects. Ratcheting is GA since v1.33, but does not cover changes to required fields, or rules using `oldSelf`. [KEP-4008](https://github.com/kubernetes/enhancements/tree/master/keps/sig-api-machinery/4008-crd-ratcheting), [CRD docs](https://kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definitions/#validation-ratcheting)
- **Limits.** Definitions are objects, so etcd's default 1.5 MiB request limit applies ([etcd](https://etcd.io/docs/v3.7/dev-guide/limit/)). CEL is budgeted at roughly 0.1 s per expression and 1 s per object ([cel/config.go](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/apis/cel/config.go)).

### Inferences
- Resolve `(namespace, group/kind)` to an immutable schema hash, and compile each schema once per process, lazily, with eviction.
- Forbid shadowing: a descendant may not redefine a group/kind that an ancestor provides. Otherwise subtree-wide list, policy and controllers break for the 2018 reasons.
- Separate *definition* (immutable, versioned, stored once) from *availability* (a binding on a namespace, inherited by descendants). This keeps the inheritance idea while adopting kcp's identity model.
- Moving a subtree can change which types exist and what is valid. Treat a move as a planned, validated operation, and key storage by stable namespace ID, never by path.
- Do not create ~2,000 live types at boot. Activate on first binding. Carry field numbers in schemas to allow binary storage and compact ownership.

### Gaps
- I found no v1.38-era measurement of memory per CRD; the 3 MiB figure is a vendor doc estimate.

## Streaming: level-triggered state over a bidi protocol

### Takeaway
Use edges for latency and levels for correctness. The right protocol is closest to incremental aggregated xDS plus etcd-style revisions, with credit-based flow control that neither has.

### Cited Findings

**What went wrong in Kubernetes**

- **Bounded history.** etcd retains 5 minutes of changes by default; after that the client gets `410 Gone` and must relist. [API concepts](https://kubernetes.io/docs/reference/using-api/api-concepts/). The watch cache targets only about 75 seconds and at most 102,400 events by default. [cacher.go](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/storage/cacher/cacher.go), [watch_cache_history.go](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/storage/cacher/watch_cache_history.go)
- **Relist storms.** A LIST took about 5x the response size in temporary memory, and 16 informers could kill a server. Neither flow control nor garbage collection protected it. WatchList streams initial state and ends it with a marked bookmark. [KEP-3157](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/3157-watch-list/README.md). It took 11 releases, and defaulted on in v1.32, off in v1.33, on in v1.34. [source](https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/features/kube_features.go)
- **Time travel.** A restarted kubelet could list from a lagging cache and start a Pod already running elsewhere. [#59848](https://github.com/kubernetes/kubernetes/issues/59848) (open since 2018). Consistent reads from cache (GA v1.34) fix the server side by checking cache progress against etcd first. [KEP-2340](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/2340-Consistent-reads-from-cache/README.md)
- **Stale controllers.** A controller can act on a cache minutes old with no signal. KEP-5647 skips reconciliation until the controller's own write is visible in its cache. [KEP-5647](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5647-stale-controller-handling/README.md)
- **Shared-fate streams.** Large range responses starved watches on the same TLS connection for tens of seconds, so controllers silently stopped. [etcd #15402](https://github.com/etcd-io/etcd/issues/15402). An idle watch straight from etcd, with an unbounded buffer, could take down the control plane. [#123448](https://github.com/kubernetes/kubernetes/issues/123448)
- **Fallbacks costlier than the normal path** cause "sticky" degradation; load must drop 2–3x to recover. [KEP-6404](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/6404-apiserver-write-throughput/README.md)
- **Controllers could not shard.** Each replica received the full stream. Server-side filtering by UID hash range is beta and on in v1.38; rebalancing is left to clients. [KEP-5866](https://github.com/kubernetes/enhancements/blob/master/keps/sig-api-machinery/5866-server-side-sharded-list-and-watch/README.md)
- **Admission control for load.** Priority and Fairness (GA v1.29) charges a watch only for its initial burst, and adjusts write cost for the watchers it must notify. [Flow control docs](https://kubernetes.io/docs/concepts/cluster-administration/flow-control/)

**xDS as the alternative** ([protocol docs](https://www.envoyproxy.io/docs/envoy/latest/api-docs/xds_protocol))

- State-of-the-world resends everything when one subscription changes; the incremental variant exists because that did not scale.
- A nonce ties each ACK/NACK to a response and is valid for one stream only.
- ACK means the client found the resources valid and intends to apply them, *not* that they were applied.
- On reconnect, the client sends `initial_resource_versions`, so only differences are resent. No server session state is assumed. (My inference: this removes the `410 → full relist` cliff.)
- Cross-type ordering is the sender's job ("make before break"); otherwise traffic drops.

### Inferences: protocol sketch
One bidi stream per controller or node agent, with separate lanes (connections, or priority-scheduled logical channels) so bulk sync cannot starve deltas or heartbeats.

1. `Hello{identity, session_epoch, protocol/schema versions, shard ranges}`. The server fences older epochs.
2. `Subscribe{id, type identity, namespace subtree, selector, known: revision or {uid→version}}`. A fresh revision resumes; a stale one gets a *diff* from the version map; only an unknown client gets a full snapshot.
3. `Upsert/Delete{object, revision}`, then `SyncedTo{revision}` both after the initial state and periodically (bookmark).
4. `Credit{n}` per subscription. When credit runs out, the server keeps only a position and coalesces to the latest state per object. Coalescing is safe because consumers are level-based.
5. `Received{nonce}`/`Reject{nonce, reason}`, kept distinct from *applied*, which is reported only through status with `observedGeneration`.
6. Writes return a revision. The client runtime blocks reconciliation of that object until its cache passes it.
7. Commands use a different contract: durable, not coalesced, at-least-once, idempotency key, deadline, fenced by epoch and target generation, with status.
8. Periodic digest comparison of subscriptions, plus periodic re-observation of the real world. Cloud APIs change out of band, so drift detection needs polling whatever the internal transport.
9. Jittered reconnect, server-side admission of initial syncs, and `GoAway` draining.

Unary calls and a read-only HTTP/JSON watch should remain for humans, CI and debugging.

### Gaps
- I found no published large-scale benchmark of bidi gRPC against Kubernetes watch. The claimed benefit is a design argument, not measured.

## Storage: limits and candidates

### Takeaway
Define a narrow storage contract first, then ship one embedded engine and one external one. Nothing in Rust is a drop-in multi-group replicated store; budget for building that layer, or delegate it.

### Cited Findings

**Limits and what providers did**

- etcd: 2 GiB default quota, 8 GiB suggested maximum, 1.5 MiB default request. [etcd v3.7 limits](https://etcd.io/docs/v3.7/dev-guide/limit/). Kubernetes is tested to 5,000 nodes and 150,000 objects per type, *on sharded etcd*. [Thresholds](https://github.com/kubernetes/community/blob/master/sig-scalability/configs-and-limits/thresholds.md). Object size matters as much: clusters of about 50 nodes can become unstable with large pods. [#134375](https://github.com/kubernetes/kubernetes/issues/134375)
- SIG etcd itself says etcd's storage "capabilities are not as strong" as its Raft and watch, and lists pluggable storage as a goal. [Vision](https://github.com/kubernetes/community/blob/master/sig-etcd/vision.md). v3.7 (July 2026) added RangeStream to avoid buffering large reads. [etcd 3.7](https://etcd.io/blog/2026/announcing-etcd-3.7/)
- **EKS, 100,000 nodes (July 2025).** Raft replaced by an internal multi-AZ journal, so replicas are no longer bound by quorum; BoltDB on tmpfs; maximum database doubled to 20 GB; hot types in separate etcd clusters for up to 5x write throughput. Static partitions were enough. Tested with over 10 million objects and 32 GB across partitions. [AWS](https://aws.amazon.com/blogs/containers/under-the-hood-amazon-eks-ultra-scale-clusters)
- **GKE.** 65,000 nodes, with the etcd API implemented over Spanner and a stateless control plane. [Google, Nov 2024](https://cloud.google.com/blog/products/containers-kubernetes/gke-65k-nodes-and-counting). A 130,000-node run was experimental and not officially supported: 13,000 QPS of *lease updates alone*, over 1 million objects, 1,000 pods/s. [Google, Nov 2025](https://cloud.google.com/blog/products/containers-kubernetes/how-we-built-a-130000-node-gke-cluster/)
- **k3s/kine.** SQLite by default for one server; embedded etcd or external SQL for HA. [k3s datastore](https://docs.k3s.io/datastore). Kine emulates revisions with one table and an auto-increment key, fills gaps with dummy rows, and finds peers' writes by polling. [Kine flow](https://github.com/k3s-io/kine/blob/master/docs/flow.md)

Partitioning works because Kubernetes needs no transactions across types (stated by AWS above).

**Candidates**

| Option | Evidence (Dec 2026) | Fit |
|---|---|---|
| openraft + local engine | [v0.10.2](https://github.com/databendlabs/openraft): API unstable before 1.0; runs Jepsen on each push; used by Databend's meta service. Multi-group support is [connection-sharing adapters](https://github.com/databendlabs/openraft/tree/main/multiraft); the repo's `stores/` directory has only in-memory stores | Best single-binary path. You own log store, snapshots, group placement and splits |
| raft-rs | [Last tagged release v0.7.0, March 2023](https://github.com/tikv/raft-rs/releases); repo active | Lower-level core with more to build |
| redb / fjall / RocksDB | redb [v5.0.1](https://github.com/cberner/redb), stable format, self-reported 1.11K durable writes/s; fjall [v3.1.13](https://github.com/fjall-rs/fjall); [rust-rocksdb v0.25](https://github.com/rust-rocksdb/rust-rocksdb) | redb for simplicity; an LSM for write-heavy status. Batch commits are essential |
| FoundationDB | [v8.0.1](https://github.com/apple/foundationdb/releases); tested to 100 TB; 5 s transactions, 10 MB per transaction, [100 KB values](https://apple.github.io/foundationdb/known-limitations.html); watches report [only that a key changed](https://apple.github.io/foundationdb/developer-guide.html) | Best large-scale tier. Needs object chunking and your own change log; separate server processes |
| Postgres | [NOTIFY rework](https://www.postgresql.org/message-id/E1vgSld-000fFk-2J%40gemulon.postgresql.org) wakes only interested listeners, but a commit lock still serialises notifiers: a [single third-party test](https://dev.to/desty2k/listennotify-performance-in-postgresql-3a82) of 18.6 and 19 RC1 plateaued near 3,900 commits/s | Good "bring your own database" tier. Use a log table with NOTIFY only as a wake-up |
| CockroachDB | Proprietary licence since 24.3; free tier under $10M revenue [requires telemetry](https://www.cockroachlabs.com/docs/stable/licensing-faqs) | Avoid as a required dependency |
| SlateDB | [v0.18.1](https://github.com/slatedb/slatedb); everything, including the WAL, goes to object storage, trading write latency; fences stale writers; [no built-in partitioning](https://slatedb.io/docs/get-started/faq/) | Good for ledger, history and backups; not the hot path |
| etcd | Proven watch contract | Fastest start, but inherits the limits and is not embeddable in Rust |

### Inferences
- Contract: a partition gives linearizable CAS, atomic multi-key writes, gap-free ordered revisions, and resumable watch with snapshot-at-revision. Promise *nothing* across partitions.
- Partition by namespace subtree (fits tenancy), not only by type. Reserve the partition ID in every revision and API token now, even while running one Raft group.
- Keep heartbeats out of consensus. Kubernetes' move to small Leases every 10 s was forced by etcd filling up ([KEP-589](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/589-efficient-node-heartbeats/README.md)), yet they still cost 13,000 QPS at 130,000 nodes. With a live stream, hold liveness in gateway memory and persist only transitions.
- Store the append-only command ledger apart from live objects; unbounded history in the hot store repeats etcd's size problem.
- Recommended order: openraft with a local engine, one node to three or five; then Postgres *or* FoundationDB behind the same trait. Do not start multi-group.

### Gaps
- No benchmark found for any Rust option under a Kubernetes-like mix. A Red Hat etcd-sharding test (Oct 2026) exists, but the page returned HTTP 403.
- I did not verify GKE's supported node maximum as of today.

## Nodes: lessons from Evented PLEG

### Takeaway
Event-driven nodes work only when one component owns state and events merely schedule a fresh read.

### Cited Findings

- **History.** Alpha v1.26; beta but off in v1.27; reverted to alpha in v1.30 after static-pod failures; redesigned in v1.36–v1.37. [KEP-3386](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/3386-kubelet-evented-pleg/README.md). Users also saw duplicate containers in one sandbox. [#121003](https://github.com/kubernetes/kubernetes/issues/121003)
- **Root cause.** Two writers: events wrote the pod cache directly while polling slowed to a fallback, creating "cache ownership, timestamp ordering, and SyncPod consistency concerns". [PR #139262](https://github.com/kubernetes/kubernetes/pull/139262)
- **New design.** Only container-stopped events matter; each requests a relist of that pod. Queues are bounded, requests are coalesced, and the normal global relist always runs. CRI events "may be delayed, duplicated, reordered, or lost". The cost: the original CPU-saving goal was abandoned. [KEP-3386](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/3386-kubelet-evented-pleg/README.md)
- **Status.** The KEP targets beta in v1.38, but the gate is still alpha and off in source. [kube_features.go](https://github.com/kubernetes/kubernetes/blob/master/pkg/features/kube_features.go)

### Inferences
- Owning both agent and runtime removes the worst constraint. The runtime can offer what CRI lacks: a sequence number per boot, replay from a sequence, and an atomic snapshot-plus-sequence read. Then resync can be rare, though never absent.
- Measure before slowing the resync: Kubernetes now counts which source detected each change, and would reduce relisting only once global relists find almost nothing new. Copy that metric.
- Nodes must keep running workloads from a local checkpoint while disconnected, and must not act on state older than the last revision they persisted.

## Multi-tenancy on the API and storage side

### Takeaway
A tree of namespaces is sound, but the precedents warn about adoption and per-tenant cost. kcp is the closest existing system and should be studied before building.

### Cited Findings

- **HNC.** A controller that added hierarchy to flat namespaces. SIG Auth archived it in April 2025 for "lack of maintainers and adopters", over objections from at least one heavy user. [kubernetes/org #5484](https://github.com/kubernetes/org/issues/5484)
- **kcp status.** Active, but pre-1.0. It removed workload scheduling in May 2023 for lack of interest and maintainers. [README](https://github.com/kcp-dev/kcp). Of six listed adopters, one is marked production (Upbound). [Adopters](https://github.com/kcp-dev/kcp/blob/main/ADOPTERS.md). It still carries a Kubernetes fork. [go.mod](https://github.com/kcp-dev/kcp/blob/main/go.mod)
- **Tree versus storage.** Each workspace is a logical cluster with a globally unique ID and its own etcd prefix; the path is only an annotation. [Shards](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/sharding/shards.md). Shards share data through a cache server because direct links grow as n². [Cache server](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/sharding/cache-server.md). Moving a workspace between shards is alpha and blocks access meanwhile. [Migration](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/sharding/migration.md)
- **Virtual workspaces.** A provider's controller sees only objects of its own API across all consumers, via a computed endpoint; sharding makes that a list of URLs to watch. [Docs](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/workspaces/virtual-workspaces.md)
- **Measured costs** ([Sep 2026](https://github.com/kcp-dev/kcp/blob/main/docs/content/developers/investigations/loadtest-report-sep-2026.md), [Apr 2026](https://github.com/kcp-dev/kcp/blob/main/docs/content/developers/investigations/loadtest-report-apr-2026.md)):
  - About 0.85 MiB and 66 goroutines per API binding on v0.31.0, before fixes.
  - Deleting a 10,000-workspace tree took about an hour, because poll delays compounded per level. Event-driven deletion with a 5-minute fallback requeue fixed the stalls. This is direct evidence *for* event-driven controllers, with a safety net.
  - A symmetric tree sustained 8 creations/s versus 2/s for a flat layout.

### Inferences
- Native hierarchy differs from HNC, which [propagated objects](https://github.com/kubernetes-sigs/hierarchical-namespaces/blob/master/docs/user-guide/concepts.md) between flat namespaces from outside. Build inheritance into resolution at read time, never by copying.
- Make inheritance narrow: policy, quotas, type availability. Ordinary objects should not be visible by default in descendants.
- Run GC, quota and policy once per shard, keyed by namespace. Enforce per-namespace object limits from the start; kcp added a total-object limit to protect shards. [Docs](https://github.com/kcp-dev/kcp/blob/main/docs/content/concepts/workspaces/object-count-limit.md)

### Gaps
- vcluster was checked only for activity ([v0.38.1, Dec 2026](https://github.com/loft-sh/vcluster/releases)). It gives each tenant its own API server, so it suits compatibility more than this design; I did not research its costs.
- Authorization is covered by another researcher.
