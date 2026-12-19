# Service

Status: design, 2026-12-19. The basic rollout rules were simulated ([`LESSONS.md`](../LESSONS.md), section 7). Rules marked **(new)** were not. Nothing ran on real nodes or clouds. Numbers marked *(estimate)* are ours.

## 1. What it is

`Service` is a program that runs in interchangeable copies, together with its rollouts, its scaling and its one stable internal address.

It merges Kubernetes' Deployment, Service, HorizontalPodAutoscaler and PodDisruptionBudget. **The merge is right**, because those four fail at their seams:

- **Missing copies.** Deployment rollouts [are not limited by disruption budgets](https://kubernetes.io/docs/concepts/workloads/pods/disruptions/), so a rollout and a drain together can remove more than either allows.
- **The copy count.** The manifest and the autoscaler both write it.
- **Label selectors.** The autoscaler counts strangers' Pods that share a label (KEP-5325). A Pod matched by two budgets cannot be evicted at all (`eviction.go:233`).
- **Stopping.** One side knows who is stopping, the other who still sends to it.

What one object does not fit, and the answer:

| A program needs | Answer |
|---|---|
| several ports | a list, on one address, with one version split |
| a port only some may use | a `NetworkPolicy` for that port |
| a second name | an alias in `Domain` |
| no address (a pure worker) | leave out `ports`: no address, no name, and the split counts copies |
| one address in front of several programs | not here. That is a `Route` (question 1) |

**It is not** for copies with their own disk or identity (`StatefulService`), one copy per node (`NodeService`), work that ends (`Job`), or traffic from outside (`Route`).

## 2. Contract

- **Program:** an OCI image that gets a stop signal and time to finish. Any copy may disappear at any time.
- **Network:** TCP, UDP, HTTP/1.1, HTTP/2, gRPC.
- **Every port must state its `protocol`.** There is no default, because gRPC treated as TCP sends everything to a few copies.

## 3. Example

```yaml
kind: Service
name: checkout
spec:
  copies: 3
  ports:
    - {port: 80, to: http, protocol: http}
  pod:
    containers:
      main:
        image: registry.internal/checkout@sha256:ab12…
        ports: {http: 8080}
        resources: {cpu: 500m, memory: 512Mi}
  uses:
    - {ref: Postgres/orders, as: DB}
```

For serious production, and a worker without an address:

```yaml
spec:
  requires: {survives: zone}
  scale:
    min: 4
    max: 40
    on: [{cpu: 60%}, {inFlight: 50}]
  rollout:
    before: [{run: Job/migrate}]
    steps: [5%, 25%]
    checks: [{errorRate: {max: 1%}}]
---
kind: Service
name: mailer
spec:
  scale:
    min: 0
    max: 50
    on: [{queue: Queue/mails, maxWait: 1m}]
  pod: {…}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `pod` | the template, owned by [`Pod`](pod.md) | required | new version, except fields that `Pod` changes in place |
| `ports[].to`, `.protocol` | a named port in `pod`; `http`, `grpc`, `tcp` or `udp` | required | new version. Each version keeps its own mapping, so a program can change its listening port safely |
| `ports[].name`, `.port` | what callers use | name: the protocol | in place. Removing a port that something `uses` fails the plan |
| `copies` | fixed number. Excludes `scale` | 1 in `dev`. **In production none: the plan fails** | in place |
| `scale.min`, `.max` | bounds | required with `scale` | in place |
| `scale.on` | `cpu` (share of what is reserved), `inFlight` (open requests per copy, counted by our proxy), `queue`, or `promql` with `perCopy`. Each with an optional `fallback` count for when the number is missing | `cpu: 60%` | in place |
| `maxDown` | copies that may be down, planned and unplanned together | 0; 1 in `dev` | in place |
| `maxExtra` | extra copies for rollouts and moves. It is the price of a quick way back | 25%, at least 1 | in place |
| `spread` | `zone` or `machine`. Strict if `requires.survives` needs it, otherwise a preference | `zone` | copies move slowly |
| `near` | `any`, `zone` or `node`: which copies callers prefer | `any` | in place |
| `oneVersionOnly` | stop all old copies before starting new ones | `false` | in place |
| `rollout.steps` | shares of traffic before 100% | none: in batches of `maxExtra` | next rollout |
| `rollout.hold`, `.watch` | shortest time per step; time at 100% before a version is stable | 5 min; 30 min | next rollout |
| `rollout.deadline` | longest time without progress | 10 min | next rollout |
| `rollout.checks` | questions to [`Telemetry`](telemetry.md), added to the built-in ones | built-in only | next rollout |
| `rollout.before`, `.after` | Jobs to run once per rollout | none | next rollout |
| `rollout.onFailure` | `goBack` or `pause` | `goBack` | in place |

**A version is the template, the port mappings and the exact `Config` and `Secret` versions they use.** Nothing else starts a rollout.

### One writer per field

| Field | Writer | In Git? |
|---|---|---|
| everything above | Git | yes |
| `wanted`: the present count, when `scale` is set | the scaler | no |
| `split`, stable and rejected versions | the rollout run | no |
| which node holds a copy | the cell's scheduler | no |
| whether a copy is ready | its node | no, and not in the core's log either |

- **With autoscaling, Git owns the bounds and the scaler owns the number.** A file that contains a machine-owned field is refused.
- Going from `copies: 10` to `scale` starts at 10. The plan says "12 now, chosen by the scaler; not changed by this".
- `kermanich scale checkout --min 30 --for 2h` raises the floor with a claim that expires. A lasting change is a pull request.

## 5. Classes

| | `dev` | `nodes` | `aws` | `google` | `azure` |
|---|---|---|---|---|---|
| Grade | dev | production | production | production | production |
| Runs on | one machine | own nodes, anywhere | one ECS service on Fargate **per running version** | Cloud Run service; worker pool without ports | Container Apps, multiple-revision mode |
| `survives` | process | machine; zone with nodes in several | zone ([rebalanced](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/service-rebalancing.html) by default) | zone ([regional](https://docs.cloud.google.com/run/docs/resource-model)) | zone, if the environment is zone-redundant ([docs](https://learn.microsoft.com/en-us/azure/reliability/reliability-container-apps)) |
| `maxDowntime` *(estimate)* | a restart | 5 s | 30 s | set by Google | set by Azure |
| Protocols | all | all | all | `http`, `grpc`, one port | `http`, `grpc`, `tcp`; [5 extra TCP ports](https://learn.microsoft.com/en-us/azure/container-apps/ingress-overview) |
| Split made by | our proxy | our proxy | weights on an internal load balancer | revision percentages | revision weights |
| Longest stop time | any | any | [120 s](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task_definition_parameters.html) | [10 s](https://docs.cloud.google.com/run/docs/container-contract) | 30 s unless set |
| Longest request | any | any | load balancer's limit | [60 min](https://docs.cloud.google.com/run/docs/configuring/request-timeout) | [240 s](https://learn.microsoft.com/en-us/azure/container-apps/ingress-overview) |

- **`survives: machine` or more needs at least two copies,** or the plan fails. It promises that the address keeps answering, not full capacity.
- `maxDataLoss` and `restoreWindow` do not apply. A copy's disk is disposable.
- A spec beyond a limit fails the plan. Nothing is shortened silently.
- **In clouds our rollout run decides and the cloud carries it out.** ECS canaries and its circuit breaker stay off, because two controllers would both decide about going back. The cost: the ECS console does not show the rollout.
- **In clouds the native scaler handles `cpu` and `inFlight`,** so it works while kermanich is down. Our scaler handles the rest.
- **Footprint:** no process per object, and about 200 bytes per copy in the store *(estimate)*. A node whose programs call an `http` or `grpc` service also runs one Envoy: about [60 MB, and 0.2 CPU at 1,000 requests/s](https://istio.io/latest/docs/ops/deployment/performance-and-scalability/), measured by Istio. That is on top of the 100 MiB budget for node agents.

## 6. How it works on our own nodes

### The address
- **A virtual IP plus a DNS name that always returns it.** There is one virtual IP in every cell that runs copies or callers. It never changes while the object lives, so stale DNS caches do no harm.
- The **caller's** node picks the copy, so there is no balancer in the middle to lose.
- `copies.checkout.…` lists the ready copies, for programs that balance themselves.

| Protocol | Balanced per | By | The split applies to |
|---|---|---|---|
| `tcp`, `udp` | connection or flow | nftables in the kernel | new connections |
| `http`, `grpc` | **request** | Envoy on the caller's node, the less busy of two random copies | every request |

- **Why Envoy** (Apache-2.0, a healthy CNCF project): it solves long-lived HTTP/2 connections, makes a 5% step really 5%, and measures errors without help from the program. The cost: frequent [security releases](https://groups.google.com/g/envoy-security-announce/c/Y_lwDnVw9hg), which we must ship within days. If it fails on a node, the kernel balances per connection until it is back.
- **The program sees the caller's address for every protocol.** Envoy [can keep it](https://www.envoyproxy.io/docs/envoy/latest/configuration/listeners/listener_filters/original_src_filter), and `NetworkPolicy` then works at both ends. The cost: connections are not shared between callers.
- **TCP stays per connection,** so new copies get only new connections. `status` shows the imbalance. The program must limit connection age itself; Datadog uses [five minutes](https://datadoghq.com/blog/grpc-at-datadog).
- **No stickiness inside,** because it overrules the split (section 10, row 11). `Route` offers a form that follows it.

### Who is told, and by whom
- **A node learns only about services its programs may call.** `uses` and policies say which. kube-proxy cannot know, so every node gets everything. KEP-0752 counts 50 MB for one changed copy with 20,000 copies on 5,000 nodes, and 10 GB before EndpointSlice.
- **Readiness goes from node to node, not through the core (new).** Each node asks the nodes it sends to once a second. After three missed answers it stops sending there. This works with the control plane down.
- Above 200 copies, a node uses a fixed subset of 100 *(estimate)*.
- **An empty list is not believed** unless it says "scaled to zero" or "deleted". The last known list stays.

### Which copies get traffic
1. Ready copies in the preferred place, then ready copies anywhere, then copies that are stopping but still answer.
2. **If more than half are not ready, readiness is ignored.** All copies that were ready once get traffic, because the check itself is probably wrong.

`near: zone` means exactly that, without hidden rules. Kubernetes calls this its third attempt (KEP-4444). Ours requires strict spreading, and the scaler follows the busiest zone instead of the average **(new)**. The cost: more copies.

### Stopping a copy
1. A replacement is ready first, unless `maxDown` allows otherwise.
2. The node tells every caller's node and every `Route` edge to send nothing new, and waits until they confirm, at most 10 s.
3. Only then does the program get its stop signal. Late connections are still accepted until it exits.
4. Afterwards its UDP flows are deleted. Its address answers "unreachable" and is not reused for 10 minutes.

No program needs a `sleep` before shutdown. Kubernetes cannot do this, because it does not know the callers.

### Placing copies
- Spreading is counted **per version** (KEP-3243), so it still holds after a rollout.
- It is checked **again later.** If one zone has two copies more than another for 10 minutes, copies move one at a time. Scaling down takes from the fullest zone.
- **A drain starts replacements first, so `maxDown: 0` never blocks it for good.** If there is no room, the drain says what is missing. Copies that are not ready may always move.

### Scaling
- Every 15 s each entry in `on` gives a count, and the highest wins. Changes under 10% are ignored.
- Up: at most double per 30 s. Down: to the highest result of the last 5 minutes, at most 20% a minute *(our starting values)*.
- **It never shrinks** while a number is missing, a rollout runs, a check fails, more than 10% of copies are not ready, or callers get 429 or 503. Low CPU can mean "stuck" as well as "idle".
- **To zero (new):** one stopped copy stays assigned to a node, with its image there. The first request waits up to 30 s while that node starts it, without asking the control plane. A worker starts only when the scaler sees its number. The plan shows this delay next to `requires`.

### The rollout
A new version starts a run. The run writes only the split. The controller keeps it true and heals both versions.

1. Run `before`.
2. Start **one** copy. It must be ready for a minute. This applies without `steps` too.
3. For each step: add copies, shift traffic, hold, check.
4. At 100%, watch. Then the version is **stable**.

Old copies stay until the next step passes, as far as `maxExtra` allows. With 25%, going back starts at once with a quarter of the old capacity. With 100% it is instant, and you pay double meanwhile.

**Checks**
- Built in: ready, restarts, and the share of errors callers see, compared with the stable version at the same moment. `grpc` is its own protocol because its errors arrive as HTTP 200.
- **"Unknown" never passes.** At the deadline, if only the new version is silent, it fails. If both are silent, the run stays, asks a person, and goes back after an hour (rule from `Telemetry`).
- One exception, for quiet services **(new)**: with under 100 requests the error share is not judged. The step holds three times longer and passes on the other built-in checks, with a note.
- If both versions get worse together, the run pauses. The cause is elsewhere **(new)**.

| Result | Cause | What follows |
|---|---|---|
| `rejected` | a check failed, or copies do not become ready | goes back, opens a revert pull request, never tries this version again by itself |
| `untested` **(new)** | no room, registry down, or blind | goes back, tries again up to three times |

- **A bad setting is a bad version** and goes the same way.
- Going back restores program and `Config` but **keeps the current `Secret` versions**, because old ones may be revoked. Only a run that the secret itself started goes back to the older secret.
- A version that cannot go back, for example after a one-way migration, sets `onFailure: pause`. Every plan prints "way back: v7" or "way back: none, because …".

**A new version during a run**

| v9 arrives while | Remaining traffic goes to | Way back |
|---|---|---|
| v8 is at a step | v7; v8 is removed | v7 |
| v8 is at 100% in its watch | v8, and its watch continues | v7 until v8 passes, then v8 |
| v9 equals v7 (a revert) | v7, at once, without steps | – |

**Control plane down halfway.** The split stays and both versions keep serving. Nobody goes back automatically, so a bad version keeps its current share: a reason to start small. Afterwards **(new)** the controller first reads what runs on the nodes, and the run repeats its current step with a full hold. The outage does not count towards deadlines, and only a tenth of a cell's runs resume at once. Otherwise every rollout would time out and go back in the same minute.

### What a user sees
Copies are rows, not objects. You can list, inspect, move and enter them, but not edit them.

```
$ kermanich copies checkout
checkout   12 wanted by scaler (inFlight 580 / 50)   bounds 4–40
v7 stable 100% of traffic    v8 trying, step 1 of 3 (5%), gets none: no copy ready

COPY     VERSION  NODE    ZONE  STATE    SINCE  STARTS
c-7f3a   v7       n-014   a     ready    3d     1
… 11 more, all ready
c-b210   v8       n-102   b     failing  4m     5    exit 1

$ kermanich why checkout
v8 does not start: 8 starts on 2 nodes, always exit 1 after 0.4 s
  last output   config error: payment.timeout: expected duration, got "2"
  changed       Config/shop-switches 14 → 15. Image unchanged
  next          goes back to v7 in 6 min
```

Failures are grouped by cause: 40 failing copies give one line. Reasons and last output are kept for a week.

## 7. Operations

No operation loses data, so none needs a signature. Deleting a `Service` that something still `uses` fails the plan.

| Day | Operation | Effect |
|---|---|---|
| 1 | create; adopt an ECS service, Cloud Run service or Container App with zero writes; import from Helm | changes the spec |
| 2 | deploy, by merge | changes the spec |
| 2 | `scale --for`, `rollout pause`, `move`, `freeze` | claim that expires |
| 2 | `rollout back`, `retry`, `skip` (recorded, with a reason) | acts, changes only status |
| 2 | `restart`: replaces copies within `maxDown`, same version | acts, changes only status |
| 2 | `exec`, `port-forward` | opens a session |
| 3 | swap the class; rename with the old name as alias | changes the spec |
| 3 | retire: refuse new connections for a day, then delete | changes the spec |

Forced cloud maintenance, such as [Fargate task retirement](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task-maintenance.html), shows as a planned move with its date.

## 8. Swapping the class

**Live, as a normal rollout between two places.** A split entry names version and place: `v8@nodes 95%, v8@google 5%`. The checks compare the places, and going back works the same way. The address stays: the caller's Envoy sends the cloud's share over TLS with a token.

The plan fails unless the target supports every port, protocol, request time and stop time; every `uses` is reachable from there; `Identity` is accepted there; and the pod uses no single-writer volume.

| Protocol | Swap |
|---|---|
| `http`, `grpc` | live, per request |
| `tcp` | live for new connections. Old ones finish or are cut at the deadline |
| `udp` | switched at once |
| no ports | live, by share of copies |

Programs that call from inside the cloud need an internal entry point there. kermanich creates it before the first step. While both places serve, requests cross between sites. The plan estimates that cost.

## 9. When things fail

| What | What happens |
|---|---|
| A copy crashes | its node restarts it, control plane or not. Callers avoid it within about a second |
| Five crashes in a row | tried once on another node **(new)**. Fails there too: the version is at fault. Otherwise: the node |
| A node goes silent | callers stop after 3 s. The core starts replacements after 30 s. If the node returns, extra copies are removed |
| A zone is lost | strict spreading counts only living zones. Copies move back slowly afterwards |
| `Telemetry` store down | scaling and built-in checks continue on live numbers. Checks that need the store are "unknown" |
| `Registry` down | running copies are unaffected. New ones start only where the image is |
| Control plane down | traffic, restarts, stops and waking from zero continue. Scaling, replacing lost nodes and rollouts wait |
| Node agent restarts | kernel rules and Envoy stay. A node is ready only once its rules are loaded |

## 10. What operating this has taught others

| # | What happened | Where | What it changed here |
|---|---|---|---|
| 1 | Removing `replicas` from a manifest, as advised when adding an autoscaler, can drop a Deployment to one copy | [HPA docs](https://kubernetes.io/docs/concepts/workloads/autoscaling/horizontal-pod-autoscale/) | no default count in production; switching keeps the present number |
| 2 | Metrics went missing, and autoscaling moved apps towards their minimum | [Heroku, Apr 2021](https://status.heroku.com/incidents/2223) | missing numbers never shrink anything; `fallback` |
| 3 | A slow network made threads wait, CPU fell, and servers were removed. Then 1,200 were requested in 14 minutes, which overloaded provisioning. Load balancers that ignored failing health checks helped recovery | [Slack, Jan 2021](https://slack.engineering/slacks-outage-on-january-4th-2021/) | no shrinking when unhealthy; limited speed up; readiness ignored past half |
| 4 | Flapping health checks made load balancers remove their own capacity. AWS is adding a limit on how much one may remove | [AWS, Oct 2025](https://aws.amazon.com/message/101925/) | the same half rule; each node judges for itself |
| 5 | Budgets that allow nothing block node upgrades. AKS [fails the upgrade](https://learn.microsoft.com/en-us/troubleshoot/azure/azure-kubernetes/create-upgrade-delete/error-code-poddrainfailure), GKE [evicts by force after an hour](https://docs.cloud.google.com/kubernetes-engine/docs/concepts/node-pool-upgrade-strategies), and some admins ignore budgets | KEP-4563 | replacement first, so `maxDown: 0` can be met; one budget for everything |
| 6 | The stop signal and the removal from balancing start [at the same time](https://kubernetes.io/docs/concepts/workloads/pods/pod-termination/). AWS shows a [20 s sleep](https://docs.aws.amazon.com/prescriptive-guidance/latest/ha-resiliency-amazon-eks-apps/lifecycle-hooks.html) as the fix | Kubernetes, AWS | callers confirm before the stop signal |
| 7 | gRPC through a Kubernetes Service loaded few copies, and new copies stayed idle. With DNS instead, rollouts left clients calling dead addresses that never answered: 900 clients made up to 30,000 attempts a second and filled connection tracking | Datadog [1](https://datadoghq.com/blog/grpc-at-datadog), [2](https://www.datadoghq.com/blog/engineering/grpc-dns-and-load-balancing-incident.md) | balancing per request; an address that never changes; dead addresses answer |
| 8 | The proxy stopped getting updates and sent to dead addresses. Restarting it hit a bug in reading a service with no copies, and every service failed | [Monzo, Oct 2017](https://community.monzo.com/t/resolved-current-account-payments-may-fail-major-outage-27-10-2017/26296/95) | readiness from node to node; empty lists not believed |
| 9 | After a short gap in one zone, 1,000 Pods stayed in two zones for over 16 hours, with nothing broken | [AWS test on EKS, Sep 2026](https://aws.amazon.com/blogs/containers/fix-pod-distribution-drift-in-amazon-eks-with-the-kubernetes-descheduler/) | spreading is checked again after placement |
| 10 | ECS goes back only to a deployment marked completed. Going back clears that mark, so a second bad deployment has no way back | [ECS docs](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/deployment-circuit-breaker.html) | the stable version is recorded separately; ECS's own logic is off |
| 11 | On Cloud Run, session affinity overrules the traffic split. On Container Apps, a changed scale rule creates a revision, and an app without ingress or rules goes to zero for good | [Google](https://docs.cloud.google.com/run/docs/configuring/session-affinity), [Azure](https://learn.microsoft.com/en-us/azure/container-apps/scale-app) | no stickiness inside; such a revision is the same version; the plan refuses that combination |
| 12 | Paused updates all resumed at once, and instances counted as healthy before their configuration was loaded. 33 regions, almost six hours | [Azure, Sep 2026](https://azure.status.microsoft/en-us/status/history/?trackingId=7Q30-010) | runs resume in portions with a fresh hold; ready means configured |

I found no good public report of zone-aware routing overloading a zone. That rule rests on the risks named in KEP-2433 and KEP-4444.

## 11. Prior art read

**`kubernetes` at `1218fe6f2048`**

| File | We take | We do differently |
|---|---|---|
| `pkg/controller/deployment/rolling.go`, `util/deployment_util.go:886-905` | surge arithmetic; remove broken old copies first | if both limits round to 0, Kubernetes allows one missing copy. Our `maxExtra` is at least 1, so we never do |
| `pkg/controller/podautoscaler/replica_calculator.go:111-150`, `horizontal.go:421` | no shrinking when a metric is missing; 10% tolerance | also looks at health |
| `pkg/proxy/topology.go` | use stopping copies when nothing else is left | adds the half rule |
| `pkg/proxy/nftables/proxier.go`, `conntrack/cleanup.go` | rules per service; delete stale UDP flows, also for services without copies | only called services; weights per version |
| `pkg/registry/core/pod/storage/eviction.go:233-260` | – | copies that are not ready can always move. There it is an option, off by default |

- **`enhancements` at `c8f520d67403`:** KEPs 0752, 1669, 2021, 2433, 3015, 3243, 3973, 4444, 4563, 5325, 5679, 5882. KEP-2021 excludes holding requests while starting from zero. We include it.
- **`terraform-provider-aws` at `2e4ba701d503`,** `internal/service/ecs/service.go:2178-2320`: "running equals desired" also holds after ECS went back by itself. The provider therefore asks for the deployment's own result, and our engine must too.
- **[Argo Rollouts](https://argo-rollouts.readthedocs.io/en/stable/features/canary/)** keeps the old version at full size when a traffic router is used. For us `maxExtra` decides.
- **AWS Builders' Library:** wait for [about 100 requests](https://builder.aws.com/content/3ErTKQOTKc5NIw031UePBPxTQ6I/automating-safe-hands-off-deployments) before judging; [stop automation](https://builder.aws.com/content/3Ev53O39izHCtWLzp4XU6t8PC1O/implementing-health-checks) when the whole fleet looks bad; [shedding load keeps CPU low](https://builder.aws.com/content/3Eun1EEyX6p2e3VYNyRLSJzLuMV/using-load-shedding-to-avoid-overload) and hides demand from the scaler.
- **Our `prototype/src/rollout.rs`:** the first two rows of "a new version during a run" follow it.

## 12. Hardest problems and cost

1. **Readiness and confirmations between nodes** are our own distributed protocol, with partial network failures. It belongs in the simulator before any node code.
2. **Envoy becomes critical** for internal HTTP: latency, memory on each calling node, urgent updates.
3. **Checks that judge correctly.** False alarms teach people to skip them.
4. **The swap** depends on a network path and accepted identities between sites.

**Cost to the user:** 25% spare room during rollouts. On full hardware the plan says how many copies do not fit.

## 13. Needs from others

- **`Pod`:** readiness separate from "started"; restarts by the node alone; a report after five crashes in a row.
- **`Telemetry`:** Envoy's request and error numbers on the live path, per version and place. Its design assumes that `Service` sees only connections.
- **`NetworkPolicy`:** closed by default, otherwise there are unknown callers. Rules that accept Envoy with the caller's address.
- **`Route`:** follow the split, confirm starts and stops, use the same Envoy build.
- **`Domain`:** internal names and aliases that also resolve inside clouds.
- **`Config`, `Secret`:** exact versions. `Config` keeps those the stable version uses.
- **`Identity`:** tokens the target cloud accepts.
- **Core:** reserve room before a stop; assigned but stopped copies; "unknown" as a node state; a limit on runs that resume together.

## 14. Open questions

1. **May `Route` also serve internal traffic?** The README limits it to traffic from outside. Then no internal address can front several programs or split by path, which teams need when they take a large program apart. Recommended: yes, with a field for its reach.
2. **A class `external`,** whose copies are fixed addresses we do not run, such as a virtual machine or a cluster being left? The address comes first, and the program moves in live. Recommended: yes. It is the cheapest way in, but stretches "the running program *and* its address".
3. **Envoy on nodes in the first release, or only kernel balancing?** Recommended: Envoy from the start. `Route` needs it anyway. Without it, gRPC canaries and built-in error checks do not work.
4. **Who owns the network between copies?** The README gives the internal address to `Service`, but `StatefulService`, `NodeService`, `Domain` and `NetworkPolicy` need the same node code. Recommended: one node network design, as [`network-policy.md`](network-policy.md) also proposes. `Service` keeps the fields.
