# StatefulService

Copies of a program that each keep a lasting identity and their own volumes. Facts were checked on 2026-12-19 unless marked as an estimate. Nothing here has been tested.

## 1. What it is

A set of numbered copies. Each copy has a number, a name, an address and its own volumes, and keeps all four when it restarts or moves to another machine.

**The one difference from `Service`:** `Service` may start a new copy before the old one stops. `StatefulService` never does. It would rather have no copy of number 2 than two.

**Position: one type, for users and for controllers.** `Postgres`, `Stream` and `Bucket` create the same `StatefulService` that a user can write. Users need it for an application with one disk, and for stateful software we have no type for: 9 of the 17 Helm charts we rendered need stable names or ordered start (`LESSONS.md`, section 9). A second, hidden type would duplicate the most dangerous code we have.

It is not:
- **High availability.** Three copies are three disks. Copying data between them is the program's job.
- **Failover.** Deciding who leads belongs to the engine's controller.
- **A backup.** Snapshots belong to `Volume`, and snapshots of several copies are not consistent with each other.

## 2. Contract

- OCI image, TCP, UDP and HTTP, as in [`Pod`](pod.md). Block devices or POSIX files, as in [`Volume`](volume.md).
- The program sees `COPY_NAME`, `COPY_NUMBER`, `COPY_ADDRESS` and `COPY_DATA_ID` (changes when the copy has new, empty volumes).
- Up to four optional questions the program can answer, over HTTP or as a command. They are our own small contract, because no standard exists.

| Question | Answer | Used for |
|---|---|---|
| `role` | a word and a rising number, such as `leader 17` | order, and the address of the leader |
| `mayStop` | yes, or not now with a reason | every planned stop |
| `handOver` | another copy is leader now | before the leader stops |
| `leave` | this copy's data has moved elsewhere | before a copy is removed |

The rising number (a Raft term or a Postgres timeline) lets us discard late answers. **`role` is advice for ordering. It never gives anyone the right to write.**

## 3. Example

An application with one disk:

```yaml
kind: StatefulService
name: wiki
spec:
  requires: {survives: machine}
  pod:
    containers:
      main: {image: registry.example.com/wiki:1.24, ports: {http: 3000}}
  volumes:
    data: {size: 20Gi, mount: /data}
```

Software that copies its own data:

```yaml
kind: StatefulService
name: search
spec:
  copies: 3
  spread: zone
  pod:
    containers:
      main:
        image: registry.example.com/search:7.2
        ports: {http: 9200, peers: 9300, admin: 9600}
        checks: {ready: {http: /ready, port: http}}
  volumes:
    data: {size: 500Gi, mount: /var/lib/search, class: local}
  questions:
    role:     {http: /role, port: admin}
    mayStop:  {http: /may-stop, port: admin}
    handOver: {http: /step-down, port: admin}
    leave:    {http: /drain, port: admin}
```

Field names inside `pod` follow the `Pod` design.

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `copies` | how many | 1 | in place, never a rollout |
| `pod` | the template | required | restarts copies one by one |
| `volumes.<name>.size` | size per copy | required | growing: in place, no restart if the volume allows it. Shrinking: replaces copies one by one, needs `leave` |
| `volumes.<name>.class` | passed to `Volume` | namespace default | planned migration, one copy at a time |
| `spread` | `machine` or `zone` | `machine` | for new copies only |
| `start` | `together` or `oneByOne`, on first creation only | `together` | in place |
| `questions` | section 2 | none | in place |
| `maxDown` | copies that may be down, planned and unplanned together | 1 | in place |
| `update.onFailure` | `pause` or `goBack` | `pause` | in place |
| `move.after` | how long a machine must be silent before a copy moves | 60 s. Local volumes: never | in place |
| `order` | `standard`, or `owner`: the controller that created this object decides | `standard` | in place |

- **A readiness check is required for more than one copy.** Without it the plan fails.
- **`update.onFailure` differs from `Service`,** which goes back by itself. An old program may be unable to read data that the new one has written.
- With `order: owner`, only the owning controller may write the object, including one row per copy: number, version, run or stop.

## 5. Classes

There is **no managed cloud version**. ECS [always deletes the volumes of service tasks](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/ebs-volumes.html). Only Google's [stateful instance groups](https://docs.cloud.google.com/compute/docs/instance-groups/stateful-migs) keep name, disks and address, and they do it for whole machines. So this type runs on nodes everywhere. The class decides which volumes are used and how an old copy is cut off.

Promises are per copy. `maxDowntime` values are estimates, without the program's own recovery time.

| Class | Volumes | `survives` | `maxDataLoss` | `maxDowntime` |
|---|---|---|---|---|
| `dev` | directory on one machine | process | 0 | seconds |
| production, own nodes, movable | replicated or network volume | machine | 0 | about 2 min |
| production, own nodes, local | local disk | process | the copy is lost with its machine | until the engine rebuilds it |
| production, AWS nodes | EBS | machine, same zone | 0 | 2–5 min; no limit if neither detach nor stop completes |
| production, Google nodes | Persistent Disk; regional disk for `zone` | machine or zone | 0 | 2–5 min, same caveat |
| production, Azure nodes | managed disk; zone-redundant disk for `zone` | machine or zone | 0 | 2–5 min, same caveat |

- `maxDataLoss: 0` covers what the program has flushed to disk.
- The cloud rows hold only once the tests in section 12 have passed.
- `restoreWindow` comes from the `Volume` class.
- With local disks, `requires: {survives: machine}` fails the plan, unless an owning controller takes over that promise.
- **Footprint:** no process per object, in any class. About 1 KiB per copy in the store, and one local request per question every few seconds (estimates).

## 6. How it works on our own nodes

### Identity

| | Restart | Move to another machine | Copy replaced with empty volumes |
|---|---|---|---|
| Number and name (`search-2`) | same | same | **new** |
| Address | same | same | new |
| Volumes, `COPY_DATA_ID` | same | same | new |
| Machine, process | same machine | new | new |

- **The number belongs to the data.** Numbers start at 0 and are never reused. A voter that comes back empty under its old name has forgotten its votes and can make a Raft group lose committed data (section 10). After some replacements a set may be numbered 0, 3, 4. Software with a fixed list of peers needs `replace name=keep`, which takes a signature.
- **One IP address per copy, for life.** Nodes route it to one machine and drop packets that carry it from any other. This protects programs that remember addresses, and shuts out an old copy on every machine we can reach.
- A copy's volumes form one group. They move together, and if one is missing the copy does not start.
- Further addresses: all ready copies, and the copy that reports `leader`.

### Cutting off the old copy

Before number 2 starts elsewhere, or before an engine promotes a new leader, we need **proof** that the old copy cannot write. A timeout is not proof. In order of preference:

| # | Proof | Own hardware | Clouds |
|---|---|---|---|
| 1 | **The node confirms it**: processes gone, volumes unmounted, devices closed, read from the kernel and not from the agent's memory | yes | yes |
| 2 | **The storage refuses the old node** | Ceph blocklist, NVMe or SCSI reservation, or the writer number of a replicated volume | detach, then read back `detached` |
| 3 | **The machine is off**, read back | power off over Redfish or IPMI | forced stop, then read back `stopped` |
| 4 | **The node stopped itself** (optional) | neighbour lease plus hardware watchdog | not accepted: a paused virtual machine's clock proves nothing |
| 5 | **A person signs** that this machine is dead | yes | yes |

**Rule: a volume may move only if its storage can refuse the old writer.** A `Volume` class that cannot do this is treated like a local disk. So the normal case on our own hardware needs neither a cloud API nor remote power control. Storage comes before power because it affects one volume, not everything on the machine.

- **Local disks cannot move.** Nobody else can write to them, so the danger is not two writers but two leaders. An engine that confirms writes only with a majority is safe by itself. Any other engine asks us for proof 3, 4 or 5 before it promotes.
- **Proof 4** is a setting per node pool, off by default. The node renews a lease with three neighbours, not with the control plane. If two of them are silent for 20 s, it stops its copies. If it hangs, the watchdog resets it. To cut the node off, the control plane needs two neighbours to confirm that they stopped renewing, then waits until the lease and the watchdog time have passed. With the control plane down, neighbours go on renewing and everything keeps running. A software watchdog does not count.
- **Nothing can be proven:** the copy stays down in the state `CutOffUnproven`, with the list of what was tried. The other copies keep running. A person checks and signs for one machine and its current boot. That machine is barred until it has booted again and dropped what it no longer owns.
- **Brake:** at most one machine, or 10% of a zone's machines if that is more, is cut off automatically at a time. If more go silent together, we are probably the ones cut off, so nothing moves and an alarm goes out.

### Order of an update

The standard order, for any program:
1. **Broken copies first,** without waiting for them to become healthy. They are down anyway. A corrected version therefore always replaces a bad one.
2. **Then copies that do not lead,** one at a time: reserve room and pull the image, ask `mayStop`, stop, start, wait until ready and stable for 30 s.
3. **The leader last:** call `handOver`, wait until another copy reports `leader` with a higher number, then restart it. Without `handOver`, the plan shows the interruption.

- `maxDown` counts every copy that is not ready, whatever the reason. Updates, drains, resizes and replacements share this one limit, and a drain asks here instead of evicting.
- No answer to `mayStop` means no. After a deadline the run pauses and says why.
- A rollout workflow writes only how many copies may run the new version, like the version split of `Service`.
- **The standard order is not always right.** Postgres needs the leader restarted first when `max_connections` is lowered. With `order: owner` the engine's controller writes the version of each copy, and we start, stop, move and cut off. If that controller is down, we still heal copies to the last rows it wrote.

### Growing, shrinking, replacing

- **Growing** always adds a new number with empty volumes. It never picks up an old volume silently.
- **Shrinking** removes the highest number that does not lead, or the one you name. `leave` must succeed first.
- **Replacing a broken copy** adds the new one first if there is room, waits until it is ready, then removes the old one.

| Event | Data |
|---|---|
| restart, update, drain, move | same volumes |
| shrink, remove, replace, delete the object | volumes are **retired**: kept with their number, shown with size and cost, no expiry |
| discard a retired volume, or set an expiry for it | lost; needs a signature |
| a volume has vanished | the copy stops with `DataMissing`. We never put an empty volume in its place |

## 7. Operations

| Day | Operation | Effect | Data loss |
|---|---|---|---|
| 1 | create | changes the spec | no |
| 1 | adopt existing disks by their ID, numbers included | creates, proposes a cutover | no |
| 2 | scale, update, resize volume | changes the spec | no |
| 2 | restart, `handOver` | status only | depends on the program |
| 2 | move copy, drain | temporary claim | no; local volumes refuse to move |
| 2 | remove copy N | changes the spec | no, retired |
| 2 | replace copy N | creates, proposes a cutover | no, retired. `name=keep`: **signature** |
| 2 | cut off copy N, until released | temporary claim | no |
| 2 | declare machine dead | status only | possible: **signature** |
| 2 | bring back retired copy N | changes the spec | no, but its data is old. The plan says how old |
| 2 | pause, shell in a copy | claim, session | no |
| 3 | hand over to another cell or installation | creates, proposes a cutover | no. The old side proves its copy is cut off, then passes on the disk IDs |
| 3 | discard retired volumes | status only | **yes: signature** |

Every waiting state has a deadline and a reason.

## 8. Swapping the class

**Planned migration, one copy at a time.** If the program can rebuild a copy from its peers (`leave` exists), copies are replaced one after another and the set stays up. Otherwise each copy stops, `Volume` copies its data, and it starts again under the same number. The plan shows the interruption. `dev` to production works the same way.

## 9. When things fail

| Failure | What happens |
|---|---|
| Program crashes | the agent restarts it on the spot, without asking anyone |
| Machine reboots | the agent starts its copies again, if the storage still accepts it as the writer. For local disks it asks the control plane, then neighbours, whether a copy was replaced. If nobody answers, it starts |
| Machine silent for less than 60 s | nothing |
| Machine lost, movable volumes | cut off, then start elsewhere in the volume's zone |
| Machine lost, local volumes | the copy stays down. An owning controller may add a new copy; otherwise a person runs `replace` |
| Machine alive but cut off | its storage is refused and other machines drop its packets. Clients on its side may read old data until the agent sees the first refused write and stops the copy |
| All copies down, such as a power cut | all start together, always, so that a majority can form |
| Control plane down | everything keeps running and restarting in place. Nothing moves |
| Retirement notice for a cloud machine | treated as a drain with a deadline. With local volumes, the plan proposes `replace` before that deadline |

## 10. What operating this has taught others

| What happened | Source | What it means here |
|---|---|---|
| A StatefulSet update with a bad image sticks. Correcting the image does not help until someone deletes the pod. Reported in 2018. Self-healing for rolling updates was rejected in review; the new `Recreate` strategy (beta in 1.38) takes all copies down | [#67250](https://github.com/kubernetes/kubernetes/issues/67250), [KEP-3541](https://github.com/kubernetes/enhancements/blob/master/keps/sig-apps/3541-add-recreate-strategy-to-statefulset/README.md) | broken copies are replaced first |
| AdGuard VPN, December 2025: the volume size in a StatefulSet is locked, so they deleted and recreated the object after a harmless resize. All Redis pods restarted, too fast, without probes. About 50 minutes of outage. One follow-up is for pods stuck on an old master's IP | [post-mortem](https://adguard-vpn.com/en/blog/redis-kubernetes-vpn-incident-post-mortem.html) | size is a normal field and never restarts; readiness check required; one IP for life |
| Timescale: updates hit the primary first, so failing over and back "is actually the usual case". Scaling down could remove the primary. They replaced StatefulSets, and reserve room with "scout" pods before a restart | [blog](https://www.tigerdata.com/blog/replacing-statefulsets-with-a-custom-k8s-operator-in-our-postgres-cloud-platform) | leader last, remove any copy, reserve before stopping |
| After a node dies, StatefulSet pods stay in Terminating until a person adds a taint. Once a pod is gone, volumes on an unhealthy node are detached by force after 6 minutes, with the log line "this volume is not safe to detach" | [KEP-2268](https://github.com/kubernetes/enhancements/blob/master/keps/sig-storage/2268-non-graceful-shutdown/README.md), `reconciler.go:283` (section 11) | proof instead of timers, automatic where the storage can refuse |
| A restarted kubelet took a volume for unmounted while it was still mounted. The other node could then have mounted it too | [Red Hat bug 1954509](https://bugzilla.redhat.com/show_bug.cgi?id=1954509) | proof 1 is read from the kernel |
| A Raft voter that restarts with an empty disk under its old ID votes for anyone. Committed data can be lost | [KAFKA-14077](https://issues.apache.org/jira/browse/KAFKA-14077) | empty volumes get a new number |
| CloudNativePG: a StatefulSet would blindly recreate a deleted volume, and break the pair of data and WAL volumes. Lowering `max_connections` needs the primary first | [why a custom controller](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/controller.md) | volumes are one group, `DataMissing`, `order: owner` |
| GitHub, 2018: a 43-second network cut led to an automatic failover across regions. Both sides had taken writes. 24 hours 11 minutes of degraded service | [analysis](https://blog.github.com/news-insights/company-news/oct21-post-incident-analysis/) | 60 s of patience; no move to another zone unless the volume's class promises it, never to another region |
| Unreachable cloud machines. EC2: a forced stop not finished after 10 minutes means a support case, a stuck termination is forced "within a few hours", and a detach "can be delayed indefinitely". Google waits up to 330 s before restarting (90 s is possible), then tries for an hour to recover local SSDs | [EC2 stop](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/TroubleshootingInstancesStopping.html), [DetachVolume](https://docs.aws.amazon.com/AWSEC2/latest/APIReference/API_DetachVolume.html), [Google timeout](https://docs.cloud.google.com/compute/docs/instances/setting-vm-host-options), [local SSD](https://docs.cloud.google.com/compute/docs/instances/host-maintenance-overview) | we read the state back; `CutOffUnproven` exists in clouds too; stateful nodes are created with 90 s; lost local copies are not rebuilt at once |
| AWS us-east-1, October 2025: new EC2 launches failed from 2:25 to 10:36 AM. Running machines stayed healthy | [AWS](https://aws.amazon.com/message/101925/) | moving a copy uses machines that already run; the plan warns when a zone has no spare room |
| Airbnb: retirements, upgrades and database changes each took nodes away on their own. They block evictions with a hook, and stop planned work while a failed node is out | [blog](https://airbnb.tech/infrastructure/achieving-high-availability-with-distributed-database-on-kubernetes-at-airbnb/) | one limit for planned and unplanned, and a drain asks first |
| Volumes outlive the objects around them. Yelp passed about 1,000 TiB of Cassandra between clusters by EBS volume ID, and stale attachments blocked pods silently. InfluxData lost production to a GitOps mistake; retained volumes saved most data, but recovery with hand-made objects took just under six hours | [Yelp](https://engineeringblog.yelp.com/2026/11/zero-copy-cassandra-kubernetes-migration.html), [InfluxData](https://www.influxdata.com/blog/deleting-production-steps-how-fix-it/) | hand-over and `bring back` are operations; retired volumes remember their copy; every wait has a deadline and a reason |

I found no public report of a force-deleted pod that provably corrupted a volume. [Kubernetes](https://kubernetes.io/docs/tasks/run-application/force-delete-stateful-set-pod/) documents the risk itself. For Azure I found little, so its row in section 5 is the weakest.

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| **Kubernetes** `1218fe6f`: `pkg/controller/statefulset/stateful_set_control.go:421-609,799`, `pkg/apis/apps/validation/validation.go:249-268`, `pkg/controller/volume/attachdetach/` (`attach_detach_controller.go:91`, `reconciler/reconciler.go:205-290`), `unhealthy-zone-threshold` in `cmd/kube-controller-manager/app/options/nodelifecyclecontroller.go:49` | at most one copy per identity; keep volumes by default; a brake when many nodes vanish | volume size can change; order by role; broken copies do not block; no timed force-detach |
| **Enhancements** `c8f520d6`: KEP-3541, 2268, 1847, 961. Resizing through the template has been requested since 2018 ([#661](https://github.com/kubernetes/enhancements/issues/661), closed in favour of #4650) and has no merged proposal in that commit | keep or delete volumes as an explicit choice | scaling up again does not reuse old volumes |
| **CloudNativePG** documentation, `main` as read on 2026-12-19 (the local copy has no commit): controller, failover, fencing, rolling updates, instance manager | role-aware order, volume groups, an isolated leader stops only if it has lost a peer too, not just the control plane | cutting off is a typed operation with proof, not an annotation |
| **KubeBlocks** `d6364081`: `apis/workloads/v1/instanceset_types.go`, `pkg/controller/instanceset/update_plan.go`, `controllers/workloads/role_event_handler.go` | removing any copy, order by role, a version number on role reports | no update strategies to choose from, no templates per copy. **The controllers are AGPL-3.0: read only, port nothing** |
| **Strimzi** [proposal 031](https://github.com/strimzi/proposals/blob/main/031-statefulset-removal.md) | a dumb set that keeps copies alive, with the order decided elsewhere | healing does not depend on the engine's controller |
| **Rook** [node loss](https://rook.io/docs/rook/latest-release/Storage-Configuration/Block-Storage-RBD/block-storage/) | blocklist the old client; bar the node until a full power cycle | on by default |
| **Medik8s** [self node remediation](https://www.medik8s.io/remediation/self-node-remediation/how-it-works/), **SUSE** [diskless SBD](https://documentation.suse.com/sle-ha/16.0/html/HA-sbd-configuring-diskless/index.html), [Patroni watchdog](https://patroni.github.io/latest/watchdog.html) | ask peers before giving up; hardware watchdog | SUSE rejects the software watchdog for production, Patroni calls it good enough. We follow SUSE |

## 12. Hardest problems and cost

1. **Proof by storage must be true for every backend.** One that accepts a late write from the old node corrupts data silently. Each backend needs a test that keeps writing from a frozen and revived node. The NVMe target in Linux has reservations [only since 6.13](https://lists.infradead.org/pipermail/linux-nvme/2024-November/051847.html), and [as submitted](https://lists.infradead.org/pipermail/linux-nvme/2024-October/050458.html) they do not survive a power loss of the target. Our minimum kernel is 6.12.
2. **`detached` in a cloud is our reading, not a promise.** The only documented fencing I found at AWS is for [NVMe reservations on Multi-Attach volumes (io1, io2, io2a)](https://docs.aws.amazon.com/ebs/latest/userguide/nvme-reservations.html). Each cloud must be tested before its class may claim `survives: machine`.
3. **An address that follows a copy** needs our own datapath, also across racks and in cloud networks.
4. **Gaps in numbering** confuse software that expects 0 to n-1, including some imported charts.
5. **Retired volumes cost money** until somebody signs.

Cutting off and its failure tests are most of the work (estimate). The controller itself is small.

## 13. Needs from others

- **`Volume`:** cut off a writer and return a proof that was read back; say whether a volume can move, and where to; groups; online growth; retired volumes; hand-over by disk ID.
- **`Pod`:** the four questions, a clean stop with a deadline, and proof that all processes are gone.
- **`Service` and the network:** one lasting address per copy, dropping its packets from any other machine, and role-based addresses.
- **Core:** boot IDs and barred machines, machine silence kept in memory, the brake per zone, remote power credentials in the broker, reserving room before a stop, a signature type for "machine is dead".
- **Cloud engines:** detach and forced stop with the final state read back, retirement notices, Google's host error timeout.
- **`Postgres`, `Stream`, `Bucket`:** a rising number with each role, and a statement whether they need proof before promoting a leader.

## 14. Open questions

1. **Merge it into `Service`?** Recommended: no. "Never two" and "never zero" are opposite rules, and a single field that flips between them is easy to overlook. This type fails the test "managed versions in at least two clouds" (`IDEA.md`, section 11). Accept it as a nodes-only exception.
2. **Who owns cutting off?** The README gives it to both `Volume` and `StatefulService`. Recommended: `Volume` does it and returns the proof, the core does it for whole machines, and `StatefulService` decides when and what follows.
3. **Should nodes stop themselves by default where there is no remote power control?** It would let leaders on local disks fail over without a person. It also stops healthy copies when a node loses all its neighbours, which bends rule 10. Recommended: optional per node pool.
4. **May retired volumes expire without a signature?** Recommended: no. Show their cost in every plan.
5. **Which addresses does the README mean by "`Service` owns the internal address"?** Copies need lasting ones too. Recommended: `StatefulService` owns its addresses and uses the datapath of `Service`.
