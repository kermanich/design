# Node

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

A **`Node`** is one Linux machine that runs our agent and accepts copies. A **`NodeGroup`** is a set of nodes that are treated alike: same purpose, same updates, same rules.

| | `Node` | `NodeGroup` |
|---|---|---|
| Who makes it | the machine, by joining | the platform team, in Git |
| Where it lives | one row in the store | configuration repository |
| What people change | nothing directly; they run operations | everything in section 4 |

So Git says which groups exist and how they behave. It does not list machines, because machines come, go and break without a commit.

**It is not:**
- a base resource that applications `use`. It belongs to the platform team, like `Entry`.
- the network. That is [`node-network.md`](node-network.md), delivered by the same agent.
- a machine installer. We need a running Linux.

## 2. Contract

- **Linux 6.12 or newer**, cgroup v2, x86-64 or ARM64. The agent refuses to start below that. Debian 13 ships [6.12](https://www.debian.org/releases/trixie/release-notes/whats-new.en.html).
- **Node to core:** Protocol Buffers over HTTP/2 and TLS 1.3. The node always dials, so it works behind NAT and needs no open port for the core.
- **Promise:** what a node was told to run, it keeps running, also without the core and after a reboot, without a time limit.

## 3. Example

```yaml
kind: NodeGroup
name: general
spec:
  class: machines
  namespaces: [/shop, /finance]
  join: {proof: tpm}
  release: 2026.12.1
  updates: {window: {days: [tue, wed], from: "09:00", to: "16:00", zone: Europe/Berlin}}
  powerControl: {redfish: {credential: Secret/bmc}}
```

```
$ kermanich node add n-17 --group general --zone a
Run this on the machine within 15 minutes:
  kermanich-agent join --core core.eu-prod.example:14610 --token kj1.7f3c…
Waiting … joined from 10.0.0.17
  TPM key   SHA256:ab12 9f04 …     compare with the machine's screen
Accept? y
n-17 ready. 32 CPUs, 128 GiB, 110 address slots
```

A group whose machines come from a cloud:

```yaml
kind: NodeGroup
name: burst
spec:
  class: aws.ec2
  namespaces: [/shop]
  size: {min: 0, max: 40}
  provider:
    aws.ec2: {types: [m8a.2xlarge, m8a.4xlarge], subnets: [subnet-0a1…, subnet-0b2…], spot: true}
```

## 4. Fields

### `NodeGroup`

| Field | Meaning | Default | A change |
|---|---|---|---|
| `class` | where machines come from (section 5) | `machines` | refused; make a new group and drain the old one |
| `namespaces` | who may place copies here, children included | none: nobody | in place; copies that lose the right move under their limits |
| `attributes` | extra typed facts, such as `rack`. The allowed names and values are declared in the root repository | none | in place |
| `join.proof` | `tpm`, `cloud` or `token` | `tpm`; `cloud` in clouds | in place, for new nodes |
| `join.accept` | `person` or `automatic` | `person`; `automatic` in clouds and for machines whose TPM key is listed beforehand | in place |
| `release` | the pinned bundle of agent, Envoy and system image | the installation's version | rolls out in waves |
| `os` | `ours` (a whole image) or `yours` (your distribution, only our programs are updated) | `yours` | reinstall |
| `updates` | `window`, `atOnce`, `order` among groups, watch times | any time; 10%, at least 1 | in place |
| `reserve` | CPU and memory kept for the system | 2% of CPU, at least 100m; 512 MiB + 3 MiB per address slot *(estimate)* | in place |
| `slots` | copies per node | 110 | in place |
| `powerControl` | `redfish`, `ipmi`, `cloud` or `none` | `cloud` in clouds, otherwise `none`, shown as a warning | in place |
| `stopSelf` | a node that loses its neighbours stops its copies (section 6) | off | in place |
| `size` | `min` and `max`, cloud classes only | required there | in place |

### `Node`, the record
Written by the core unless noted. About 1 KB per node *(estimate)*.

| Part | Content | In the log? |
|---|---|---|
| Identity | permanent ID, name, public node key, how it proved itself | yes |
| Place | group, zone, attributes, address ranges | yes |
| Facts the node reports | CPU type, kernel, boot ID, release, capacity, devices, KVM, features it supports | when they change |
| State | see section 6 | when it changes |
| Claims | drain, pause, barred | yes |
| Pulse | last message, free memory, disk fill, pressure, clock offset | **never**: memory only, and `Telemetry` |

- **Labels are core-owned.** Group, zone and attributes decide where a copy may go, and a node cannot set them. Kubernetes had to add this rule later (KEP-279).
- **Facts can only exclude.** A node may say "I have no GPU". If it lies and claims one, the copy fails there; it never gains a right.
- **Countable things:** CPU, memory, disk, network rate, processes, address slots, attachment slots and devices. The store refuses a placement whose count is gone, so two schedulers cannot overfill a node.

## 5. Classes

| Class | Grade | Machines are | Proof at joining | Power control |
|---|---|---|---|---|
| `dev` | dev | the one machine you have, or a small VM on a Mac | none | none |
| `machines` | production | yours: metal or VMs you made | TPM, or token | Redfish, IPMI, none |
| `aws.ec2`, `google.compute`, `azure.vm` | production | made and removed by our cloud engine | statement signed by the cloud | stop, then read back |

**Promises.** A node has no `survives` of its own: it is the thing that others must survive. What we promise is that a lost core, Git, registry or neighbour stops nothing on it.

**Footprint per node** *(estimates)*: agent with network and resolver 100 MiB, telemetry worker 30 MiB, Envoy 60 MiB where programs call HTTP services, about 3 MiB per copy. `dev` runs the agent alone, about 60 MiB.

### Store members and worker nodes

| | Store member | Worker |
|---|---|---|
| Runs | core, store, OpenBao, and the agent | the agent |
| How many | 1, 3 or 5 per cell | up to 5,000 |
| Core and OpenBao run as | system services from the host's disk, **never as copies** | – |
| Updated | one at a time, each caught up before the next | in waves |

- **Small sites use the same three machines for both.** The core gets its own reserved memory and disk, and copies can never take them. From about 50 nodes we advise separate members *(estimate)*, because a busy neighbour slows the log's disk.
- Draining a member moves copies, not the store. Taking a member out of the store is its own operation and is refused if it would break the majority.

## 6. How it works on our own nodes

### Joining
1. `node add` makes a **token: one use, 15 minutes, for one named node in one group**. It also contains the fingerprint of the core's key, so the node cannot be lured to a false core.
2. The agent creates its **node key** in the TPM. Without a TPM the key is a file, and `doctor` lists that node.
3. With a TPM, the core sends a challenge that only the chip holding the key can answer. A machine listed beforehand by its TPM key needs no token at all.
4. A person compares the fingerprint and accepts. Only then does the node get labels, address ranges and copies.

**The node key does not expire.** The core's list of nodes decides who is valid. OpenBao signs certificates for workloads only. Core members prove themselves with their own node keys, otherwise a cold start would wait for itself.

**What a stolen secret gives:**

| Stolen | The thief can | The thief cannot |
|---|---|---|
| Token, before use | register one machine under that one name, then wait for a person | get copies, secrets or the network map before somebody accepts a strange fingerprint; choose group, zone or name |
| Token, after use | nothing. A second use blocks the name and raises an alarm, because one of the two users is false | |
| Token, with `accept: automatic` and no listed TPM | act as one node: read secrets of copies placed there | read others, or attract copies. **So the plan warns about this combination** |
| Disk, node with TPM | read images and logs | open sealed secrets or volumes, or pose as the node |
| Disk, node without TPM | be the node | hide: two live machines with one key are both blocked |

Two connections with one key are normal when one is a leftover of a broken link. Same boot ID: the newer one replaces the older. Different boot IDs while the older still answers: both are blocked.

### The protocol between node and core

A node keeps two connections to one core member: a small one for **control** and one for **bulk**, so a large transfer never delays a stop order. If a member fails, it tries the next.

| Direction | Content | Connection |
|---|---|---|
| node → core, first | `hello`: node ID, boot ID, agent version, supported features, last revision applied per list | control |
| core → node | **orders**: stop, cut off, reject a version, close. Numbered, repeated until confirmed | control |
| both | pulse every 5 s | control |
| core → node | **lists**: copies, NodeServices, network, policy, names, releases | bulk |
| core → node | sealed secrets, image holders, session tickets | bulk |
| node → core | state of each copy, always the whole state and only the newest; confirmations | control |

Rules:
1. **The node writes to disk, then acts, then confirms.** The last confirmed list is what it starts from after a reboot.
2. **Lists travel as changes** from a known revision. If the revision does not match, the node asks for the whole list. Once an hour both sides compare a checksum, with a random offset, so a lost message heals without an event.
3. **A copy missing from a list is not a stop order.** The node reports "running, not listed", and the core answers with `stop` or `keep`. So an empty or damaged list stops nothing.
4. **Newer wins, and the node checks.** Every message carries the term of the core's leader and the store's history number. A node refuses an older term. If the store was restored from a backup, the history number changes. The node then keeps everything, reports what it runs, and the core adopts it.
5. **Being alive is cheap and comes first.** A connected node counts as alive before its lists are in step. After a core restart at most 100 nodes resynchronise at once *(estimate)*; the others wait with a live pulse. Reconnects are spread over 30 s.

**Cost:** 5,000 nodes make 1,000 small messages a second, in memory. Core members tell the leader once a second which nodes they hear, as a bit per node.

### Different versions of core and agent
- **The core is updated first. It supports agents up to 12 months old**, and one release newer than itself, so that the core can be rolled back alone.
- **Features are declared, not guessed from versions.** The scheduler places a copy only where the node supports what its `Pod` needs.
- **An unknown field is refused, never ignored.** The node answers "I do not know `isolation: X`", and the copy is placed elsewhere.

### Who says that a node is lost

Only the core's leader, and only after asking others.

| State | When | What follows |
|---|---|---|
| `ready` | pulse arrives, rules loaded, NodeService gates open | gets copies |
| `closed` | drain, full disk, missing gate | keeps copies, gets none |
| `silent` | no pulse for 15 s | gets no new copies |
| `unreachable` | no pulse for 30 s, but a neighbour still sees it | **nothing moves.** Its copies work and serve traffic |
| `lost` | no pulse for 30 s, and none of three neighbours sees it | `Service` starts replacements. `Job` decides by its own rule. `StatefulService` waits until 60 s, then asks for the cut-off |
| `cut off` | a proof exists (below) | volumes may move |
| `dead` | power read back as off, or a person signed | as `cut off`, for the whole machine |

- **Neighbours know already.** Nodes check each other every second for traffic ([`service.md`](service.md)). Three of them, in different racks or zones if possible, are asked.
- **After a change of leader all clocks start again**, with 60 s of grace.
- **The brake:** at most one node, or 10% of a zone if that is more, is being replaced at a time.
- **If more than a third of a zone goes silent within two minutes, nothing moves** and an alarm goes out, because the fault is probably ours. One exception: the core's majority sits in other zones, and nodes in two other zones see none of that zone. Then the zone is gone, and `Service` copies that require `survives: zone` are replaced in portions. Volumes still need proof.
- **A node that returns** first gets its stop orders, removes surplus copies, and only then becomes `ready`.

### Cutting off, and the proof for `Volume`

`StatefulService` decides when, `Volume` asks its storage first, and the node layer supplies the rest:

| Proof | Who | What counts |
|---|---|---|
| The node stopped it | agent | the copy's control group is empty and its devices are closed, **read from the kernel** |
| The machine is off | core, through the credential broker | power off by Redfish or IPMI, or a cloud's forced stop, then **read back** `off` or `stopped`. A sent command is no proof |
| The node stopped itself | group with `stopSelf` | two of three neighbours confirm that renewals ended, then the lease and a hardware watchdog's time have passed |
| A person signs `confirm-dead` | signature | for one machine and its current boot ID |

- Power off hits every copy on the machine. So it is used only when storage cannot refuse the writer, and only for a node that is already `lost`.
- **A machine that was cut off is barred** until it boots with a new boot ID and has dropped what it no longer owns.
- No proof available: the copy stays down with the list of what was tried. **Time alone never moves a volume.**

### Without the core, and after a reboot

1. The boot loader starts the last proven system. Clock: never earlier than the last time saved on disk, then corrected from the site's time servers.
2. The agent unseals its keys and loads the network rules from disk before any copy starts.
3. NodeServices start, then the other copies, as [`node-service.md`](node-service.md) defines.
4. A copy with a single-writer volume starts only if its storage accepts it as the writer. A copy on a local disk asks the core, then the neighbours, whether it was replaced. If nobody answers, it starts.

**Works without the core, without limit:** restarts, reboots, health checks, traffic, names, local sessions for a node administrator. **Waits:** new copies elsewhere, replacing lost nodes, joining, rollouts, secrets a node does not hold yet.

### Drain: a claim that expires

`kermanich node drain n-17 --for 2h --why "new memory"`

1. The node is `closed`. The plan lists every copy, where it goes, and what cannot move.
2. Replacements start first. `Service` keeps to `maxDown`, and `StatefulService` asks `mayStop`. A drain **asks the owner and never evicts**.
3. Copies on local disks cannot move. They are stopped in place at the end if their owner agrees. Otherwise the drain waits and names them.
4. NodeServices stop last. The state is `drained`.
5. `undrain`, or the end of the claim, opens the node again.

- **There is no silent force.** GKE evicts by force after an hour. Here the drain says who refuses and why, and a person decides. If a cloud will take the machine anyway, the drain carries that deadline, and the plan shows what will be cut.
- Drains, agent updates, system updates and NodeService rollouts share **one budget per group: 10%, at least one node**.

### Updating agent and system

One **release** is a tested bundle: agent, holder, Envoy, resolver, and with `os: ours` the whole system image. Nothing on a node updates itself. With `os: yours` the join check refuses unattended upgrades that are switched on, unless the group says `allowUnattended: true`.

**Waves** are those of [`node-service.md`](node-service.md): one trial node per kind, 5% of one zone, the rest of that zone, then zone after zone, each with a watch. *Update now* shortens the watches to 5 minutes but keeps the trial nodes.

| | Agent, Envoy, resolver | System image and kernel |
|---|---|---|
| How | new version beside the old one, switch, 2 minutes on trial | written to the second partition, then one trial boot |
| Copies | keep running: holders, kernel rules and volumes do not depend on the agent | moved by a drain, or restarted in place if they sit on local disks |
| Way back | by the node alone, if it is worse than its baseline | the boot loader returns to the old partition by itself when the trial boot is not confirmed |
| 5,000 nodes | about 4 hours *(estimate)* | about 1 to 2 days *(estimate)* |

- **The trial is written to disk before the switch.** A crash or reboot during it starts the old version.
- **Baseline:** core, gateway and DNS reachable, neighbours reachable at full packet size, other copies ready.
- The agent writes its state in a format that the previous release can read, until the new one is confirmed.
- **A paused rollout resumes as a new one**, from the first wave.

### Images on the node

The agent unpacks each image once into a read-only EROFS file, shared by all its copies. Holders also keep the original blobs ([`registry.md`](registry.md)). Before starting a copy, the node checks the digest and the core's admission record.

**Never cleaned up:** images of running and assigned copies, of the last stable version of each workload here, of NodeServices (old and new), of scheduled Jobs assigned here, of holders, and the release itself. The list is kept by the agent on disk. If it cannot be read, nothing is deleted.

Everything else goes, oldest use first, once the disk is 80% full, down to 70%. An image pulled less than 10 minutes ago stays.

### Disk pressure
The disk is divided when the node joins, with kernel quotas: agent state (2 GiB), images, scratch and logs. Volumes have their own pool. One copy can only fill its own share, and the agent can always write.

| Images or scratch filled | Action |
|---|---|
| 80% | clean images and delivered logs |
| 90% | `closed`; no new copies |
| 95% | remove `low` copies, then those over their `disk`, as [`pod.md`](pod.md) says |

File counts are limited and watched like bytes. Memory pressure closes the node and pauses `stuck` checks. It moves nothing, since reservations already fit.

### Nodes that come from a cloud
- **Grow:** when copies do not fit, the engine asks for machines of the listed types, with room for all NodeServices counted first. It makes at most 10, or 10% of the group, at once *(estimate)*. A machine counts as room only when it is `ready`.
- **Joining:** the cloud's signed statement, accepted once, before any workload runs, and only for an instance this engine created. **No token is put into machine metadata.**
- **Shrink:** a node that could be emptied for 15 minutes is drained like any other. It is kept if a copy says no. `size.min` holds.
- **Notice of removal:** EC2 spot gives [two minutes](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/spot-instance-termination-notices.html), [Google](https://docs.cloud.google.com/compute/docs/instances/spot) and [Azure](https://learn.microsoft.com/en-us/azure/virtual-machines/spot-vms) at most 30 seconds, best effort. It becomes a drain with that deadline. The plan refuses `StatefulService` on spot machines unless the workload allows it.
- **Gone:** "terminated", read back from the cloud, is proof of death. The node retires itself unless it held a local volume. "Not found" is not proof.

### Taking a node away
`retire` drains, checks that no local volume holds the only copy of data, removes the node key from the list, and wipes the sealed keys. All its certificates and tokens follow `revoke Node` in [`identity.md`](identity.md). A machine that is already gone needs `confirm-dead` first. **Own machines are never removed automatically, however long they are silent.**

## 7. Operations

| Day | Operation | Effect | Data loss |
|---|---|---|---|
| 1 | `add`, `accept` | acts, status | no |
| 1 | `doctor`: kernel, TPM, clock, firewall, packet size, foreign network rules | reads | no |
| 2 | `drain`, `close`, `pause updates` | expiring claim | no |
| 2 | update, update now, roll back | changes the spec | no |
| 2 | `reboot`, with or without drain | acts | no |
| 2 | `cut-off`, power off | acts | no, but stops every copy there |
| 2 | `confirm-dead` | status only | **can corrupt**: signature |
| 2 | `replace-key`, after a new mainboard or a theft | acts, like joining again under the same name | no |
| 2 | shell on the node | opens a session, recorded; needs its own right | no |
| 3 | `retire` | acts | **yes if a local volume has no other copy**: signature |
| 3 | delete a group | changes the spec; refused while it has nodes | no |

## 8. Swapping the class

Live, by making a second group and draining the first. A node never changes its class. Copies on local disks move as their own type describes.

## 9. When things fail

| Failure | What happens |
|---|---|
| Core down | everything keeps running, also after reboots. Nobody is declared lost |
| Agent crashes | copies, rules and Envoy stay. It restarts and reads the kernel first |
| Agent cannot start at all | after three tries the previous version starts. Copies keep running; the node becomes `silent`, and neighbours keep it from being `lost` |
| Holder of one Pod crashes | that Pod restarts |
| TPM does not release the key | the node runs nothing that needs a secret, and asks to join again. `replace-key` fixes it |
| Local store damaged | running copies stay. The agent rebuilds its list from the kernel and the core. With the core down it starts nothing new |
| Core restored from an old backup | nodes hold and report; the core adopts what runs |
| Two machines with one key | both blocked from new copies, secrets and cut-off decisions; running copies stay |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| **Heartbeats filled the database.** Kubernetes nodes wrote their whole status, about 20 KB, every minute. With a planned feature that would have been 150 MB a minute at 5,000 nodes. Small lease objects took over the heartbeat, and the status is now sent every 5 minutes. At 130,000 nodes the leases alone need 13,000 writes a second | KEP-589, [Google, 2025](https://cloud.google.com/blog/products/containers-kubernetes/how-we-built-a-130000-node-gke-cluster/) | the pulse stays in memory; only changes of state are logged |
| **AWS, 20 Oct 2025.** The manager of EC2's physical servers lost its leases. On recovery there were so many to renew that they timed out before the work was done, and it made no progress: "congestive collapse". There was no recovery procedure. Running instances were not affected | [AWS](https://aws.amazon.com/message/101925/) | alive is separate from in step; a limit on resynchronising; a cold start with 5,000 nodes is a release test |
| **Evicting during a partition.** Kubernetes stops evictions when all nodes look dead, and slows or stops them when 55% of a zone does. But nodes marked before the limit was reached are evicted anyway. With three nodes or fewer the slow-down does not apply | [#131481](https://github.com/kubernetes/kubernetes/issues/131481), [EKS guide](https://docs.aws.amazon.com/eks/latest/best-practices/hybrid-nodes-kubernetes-pod-failover.html) | neighbours are asked first; a move is decided for the whole picture, not node by node; the same rule at three nodes |
| **Stolen join tokens.** On GKE a token from the machine's metadata let an attacker register as a node, then again under the name of a real node, and read its secrets. On AKS a plain pod could fetch such a token (fixed). GKE's answer is proof by virtual TPM | [Rhino](https://rhinosecuritylabs.com/cloud-security/kubelet-tls-bootstrap-privilege-escalation/), [Mandiant, 2024](https://cloud.google.com/blog/topics/threat-intelligence/escalating-privileges-azure-kubernetes-services) | one use, one name, a person accepts; no token in metadata; a name in use cannot be joined again |
| **Expired node certificates.** OpenShift must run for 24 hours before it may be switched off, and can be resumed only within 90 days; then a person may have to approve certificate requests. AKS has its own guide for nodes that are not ready because certificates expired | [OpenShift](https://github.com/openshift/openshift-docs/blob/main/modules/hibernating-cluster-about.adoc), [AKS](https://learn.microsoft.com/en-us/troubleshoot/azure/azure-kubernetes/availability-performance/node-not-ready-expired-certificates) | node keys never expire; the list of nodes decides |
| **Unattended updates.** Datadog's machines installed a systemd patch between 06:00 and 07:00 UTC, in several regions and clouds. Restarting one service removed network rules | [Datadog, 2023](https://www.datadoghq.com/blog/engineering/2023-03-08-deep-dive-into-platform-level-impact/) | nothing updates itself; waves go zone by zone |
| **A pause ended, and everything resumed together.** Many Azure gateways were updated at once. They counted as healthy before their configuration was loaded, so the second of a pair was updated too early. After about 30 minutes they used the last good copy on disk | [Azure, 30 Sep 2026](https://azure.status.microsoft/en-us/status/history/?trackingId=7Q30-010) | resuming starts at the first wave; `ready` means rules are loaded; the last good copy is used at once |
| **The clean-up removed an image the node itself needed.** On EKS with Ubuntu, disk pressure deleted the pause image, and "the node can no longer create pods" | [Launchpad, 2022](https://bugs.launchpad.net/bugs/1968830) | one list of protected images, kept by the same agent that deletes |
| **Cloned machines.** Two virtual machines had the same hardware address, which the network plugin used as a name, and the network did not start. Kubernetes' guide still asks people to check for copies by hand | [kubeadm #31](https://github.com/kubernetes/kubeadm/issues/31), [guide](https://kubernetes.io/docs/setup/production-environment/tools/kubeadm/install-kubeadm/) | identity is a key made at joining, never an ID found on the machine; two live boots with one key are blocked |
| **Saving nodes cost availability.** Salesforce moved over 1,000 clusters to Karpenter. Packing copies tighter interrupted programs with a single copy, and wrong disruption budgets blocked node replacement | [AWS blog](https://aws.amazon.com/blogs/architecture/how-salesforce-migrated-from-cluster-autoscaler-to-karpenter-across-their-fleet-of-1000-eks-clusters/) | shrinking is a normal drain; replacement first; a blocked drain names who blocks it |

We found no first-hand post-mortem of an outage caused by expired kubelet certificates, only vendor guides. Several older reports of mass evictions could not be opened, so they are not cited.

## 11. Prior art read

Kubernetes at `1218fe6f`, enhancements at `c8f520d6`, youki at `76d26874`.

| Source | Take | Do differently |
|---|---|---|
| `pkg/controller/nodelifecycle/node_lifecycle_controller.go:1057-1140, 1342-1360` | stop everything when all look dead; reset clocks when the controller was blind | asks neighbours; unmarks nodes also in a partial failure |
| `pkg/controller/nodelifecycle/config/v1alpha1/defaults.go`, `defaulttolerationseconds/admission.go:44` | – | 50 s plus 300 s before copies move there. Ours is 30 s, because neighbours confirm |
| `cmd/kube-controller-manager/app/options/nodelifecyclecontroller.go` | a limited rate per zone (0.1 nodes a second, 0.01 in a sick zone) | a limit on work in progress, not on speed |
| `staging/src/k8s.io/client-go/util/certificate/certificate_manager.go:729-738` | spread renewals, at 70–90% of life | no node certificate to renew |
| `pkg/kubelet/images/image_gc_manager.go:499-540, 579`, `v1beta1/defaults.go:152-160` | oldest use first; protected images; a minimum age | 80/70 instead of 85/80; protection by the agent's own list, not the runtime's mark |
| `pkg/kubelet/eviction/eviction_manager.go:398, 484` | clean the node before touching a copy | quotas per copy make the last step rare |
| `pkg/kubelet/nodestatus/setters.go:244-255` | compare boot IDs | the boot ID is also part of every cut-off and signature |
| KEP-589, KEP-5328, KEP-5683, KEP-2000, KEP-4563 | small pulse; declared features; drain as a stated condition; orderly shutdown; asking before eviction | shutdown is a short drain known to the core |
| [version skew policy](https://kubernetes.io/releases/version-skew-policy/) | kubelets may be three minor versions older, never newer | 12 months, and one release newer for a core rollback |
| youki `crates/libcontainer/src/container/container_kill.rs:96-138` | `libcontainer` starts containers | it freezes, lists and signals processes one by one. We use the kernel's `cgroup.kill` and read back an empty group, because that is the proof |
| [systemd boot assessment](https://systemd.io/AUTOMATIC_BOOT_ASSESSMENT/), [Talos](https://docs.siderolabs.com/talos/v1.9/configure-your-talos-cluster/lifecycle-management/upgrading-talos) | counted trial boots; two images, the new one permanent only after it checked itself | confirmed by our baseline, which includes neighbours and copies. Talos goes back alone only if the boot fails |

## 12. Hardest problems and cost

1. **Telling "lost" from "cut off".** Neighbours answer most cases, not a fault that hits them as well. This belongs in the simulator first, together with the protocol.
2. **Resynchronising after a core outage**, which looks harmless at 50 nodes.
3. **Power control in practice.** Management controllers hang, have old firmware and share a network with what failed. Each vendor needs tests with read-back.
4. **An own system image** means security updates within days, for years. That is a team's work, so it comes later.

**Cost:** about 25,000 lines of Rust for agent, joining, local store, image store, updates and core side, without the network *(estimate)*. Waves, trial and boot guard are shared with `NodeService`.

## 13. Needs from others

- **Core:** the leader's pulse table; terms and a history number that changes on restore; rows for nodes and claims; the shared budget per group; the signature type "this machine is dead".
- **OpenBao and the courier:** power credentials; secrets sealed for a node key. Nodes and core members must reconnect while both are down.
- **`node-network.md`:** neighbours' answers, full-size probes, and "rules loaded" as part of `ready`.
- **`Volume`:** which local volumes are the only copy; the answer to "may this writer start?" without the core.
- **`StatefulService`, `Service`, `Job`:** one use of the state `lost` as defined here; extra patience is their own setting.
- **`Registry`:** holders, resumable downloads, admission records.
- **`Telemetry`:** comparison of updated and waiting nodes; pulse data for people.
- **`Identity`:** `revoke Node`, and the node key as its root.
- **Cloud engines:** create, stop and terminate with the final state read back; removal notices.

## 14. Open questions

1. **May a group accept nodes automatically with only a token?** Large sites without TPM want it. *Recommended: yes, with a warning in every plan, and refused for namespaces marked production.*
2. **Our own system image?** *Recommended: not at first. Support Debian 13 and one Red Hat family release with `os: yours`, and add an image built from a distribution, with two partitions, after the agent is stable.*
3. **`stopSelf` by default where there is no power control?** *Recommended: no, as in `stateful-service.md`. It stops healthy copies when a node loses its neighbours.*
4. **Should nodes be listed in Git?** It would make every machine reviewable, and every dead disk a pull request. *Recommended: no. Groups in Git, nodes as records with an audit trail. TPM keys may be listed beforehand.*
5. **How old may an agent be?** Twelve months suits edge sites and costs us test work. *Recommended: 12 months, and test the oldest supported agent in every release.*
