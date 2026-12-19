# NodeService

Design, 2026-12-19. Nothing here was tested. Numbers marked *(est.)* are my estimates.

## 1. What it is

A `NodeService` runs one copy of a program on every matching node. Kubernetes calls this DaemonSet.

**Who still needs it.** Most DaemonSets in a Kubernetes cluster are parts of the platform. In kermanich those are in the node agent.

| Today a DaemonSet | In kermanich |
|---|---|
| Network plugin, service proxy, storage plugin, secrets plugin, node DNS cache | node agent |
| Log, metric and trace collectors | node agent, configured by `Telemetry` |
| GPU and other kernel drivers | the node image. A driver cannot be replaced while programs use it ([NVIDIA](https://docs.nvidia.com/datacenter/cloud-native/gpu-operator/26.7/gpu-driver-upgrades.html)) |
| Security scanners, vendor monitoring agents, GPU health exporters | **`NodeService`** |
| Local helpers: StatsD receiver, model cache, gateway to devices at an edge site | **`NodeService`** |

**It is for users, never for our own components.** Nothing that is needed to replace a `NodeService` may itself be one. The node agent and its network are released with the node (section 13).

**Why not a mode of `Service`.** They share the `Pod` template and the rollout workflow, and that code should be shared. The rest of `Service` has no meaning here:

| `Service` | `NodeService` |
|---|---|
| Number of copies is chosen and scaled | Follows from the nodes |
| Version split is a share of traffic | Version split is a set of nodes |
| One address, balanced over all copies | Same address on every node, always the local copy |
| A copy can move when a node drains | It cannot move; it stops last |
| Never gets host access | May ask for it |

The last row decides it. With its own type, "who may touch the host" is one rule on one kind.

**It is not** a way to install software on the host, load kernel modules, or store data that matters. Run-once work on every node is a `Job` question.

## 2. Contract

- OCI image and runtime, as in [`Pod`](pod.md). TCP, UDP or a Unix socket for local users.
- The promise: every matching node that is reachable runs exactly one healthy copy of the version chosen for it. Two run briefly during an overlapping update.
- A missing copy is always visible, per node, with a reason.

## 3. Example

A local StatsD receiver and a program that uses it:

```yaml
kind: NodeService
name: statsd
spec:
  pod:
    containers:
      main:
        image: registry.example/statsd@sha256:4be1…
        resources: {cpu: 50m, memory: 64Mi}
  ports:
    - {name: statsd, port: 8125, protocol: UDP}
---
kind: Service
name: shop
spec:
  uses:
    - {ref: NodeService/statsd, as: STATSD}   # STATSD_HOST, STATSD_PORT
```

A security agent that needs the host:

```yaml
kind: NodeService
name: runtime-guard
spec:
  nodes: {groups: [general, edge]}
  gate: new
  pod:
    containers:
      main:
        image: registry.example/runtime-guard@sha256:91c0…
        resources: {cpu: 200m, memory: 512Mi}
  hostAccess:
    processes: read
    kernel: observe
    reason: detect attacks at run time
```

The matching grant, in the root repository, added once with signatures:

```yaml
kind: HostAccessGrant
name: security-agents
spec:
  namespace: /platform/security
  images: {repository: registry.example/runtime-guard, signedBy: security-team}
  allow: {processes: read, kernel: observe}
  nodes: {groups: [general, edge]}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `pod` | Template from `Pod`. A memory limit is mandatory | required | new version, in waves |
| `nodes` | Typed selection: `groups`, `zones`, `arch`, `devices` | every node the namespace may use | in place; copies start and stop in waves |
| `sizes` | CPU and memory by node size, such as `{upToCpu: 4, cpu: 100m, memory: 256Mi}`. First match wins | values in `pod` | restarts copies on the affected nodes, in waves |
| `ports` | TCP or UDP port, or `socket: name.sock` | none | new version |
| `hostAccess` | What it needs from the host (section 6) | none | new version; must fit a grant |
| `gate` | `none`, `new` or `always` (section 6) | `none` | in place |
| `update` | `overlap` starts the new copy first, `replace` stops the old one first | `overlap`; `replace` with the host network or an exclusive device | in place |
| `rollout` | `atOnce`, watch times, `window`, `downloadRate` | section 6 | in place |
| `keep` | A directory on the node that survives updates, with a size limit | none | new version. Removing it deletes the directory |
| `withoutNodes` | `refuse`, `sidecar` or `skip` (section 5) | `refuse` | in place; `sidecar` rolls the services that use it |

Not offered: number of copies, scaling, tolerations, priority numbers, a `privileged` flag, or an "update only when deleted" mode.

## 5. Classes

| Class | Implementation | Promises | Footprint of our part |
|---|---|---|---|
| `dev` | The one local node | `survives: process` | nothing beyond the program |
| Own nodes, `production` | Node agent, in waves | `survives: process` on each node; losing a machine costs only its own copy. `maxDowntime` at an update: 0 with `overlap`, under 30 s with `replace` *(est.)* | no extra process; one row per node, about 200 bytes *(est.)* |
| AWS, Google, Azure virtual machines with our agent | Same as own nodes | same | same |
| AWS ECS Managed Instances | ECS Managed Daemon | same, with weaker rollouts: no trial nodes, and an update replaces machines | ECS agent |
| Cloud Run, Fargate, Azure Container Apps | none; see below | none | none |

`maxDataLoss` and `restoreWindow` do not apply, because a `NodeService` holds no data that matters. We ship no third-party engine here, so there is no engine licence to track.

**Where there are no nodes.** [Fargate](https://docs.aws.amazon.com/eks/latest/userguide/fargate.html) has no DaemonSets or privileged containers, [Cloud Run](https://docs.cloud.google.com/run/docs/container-contract) has no privileged mode, and [Container Apps](https://learn.microsoft.com/en-us/azure/container-apps/containers) allows none. `withoutNodes` decides:

- `refuse`: the plan fails. A silently missing security agent is the worst outcome, so this is the default.
- `sidecar`: every copy of a service that lists it in `uses` gets the container beside it, at `localhost`. Allowed only without `hostAccess`. It is paid per copy, not per node, and updating it rolls those services. Cloud Run allows [10 containers per instance](https://docs.cloud.google.com/run/docs/deploying).
- `skip`: an accepted gap. Every plan of a workload there repeats "not covered by NodeService/runtime-guard".

Host-level security has no equivalent there. It becomes the cloud's job, through that cloud's own resource type.

## 6. How it works on our own nodes

### Nodes decide
The cell works out which nodes match, from labels the control plane owns. A node cannot label itself into a selection. It then sends each node a list: which `NodeService`, which version. The node stores the list, runs it, and keeps running it alone for as long as it is cut off. No controller creates copies one by one, so nothing fights a node that is shutting down.

### Start and gate
NodeServices start before ordinary copies. What happens if one does not become healthy depends on `gate`:

| `gate` | Effect |
|---|---|
| `none` | Only services that list it in `uses` wait, because they are placed only on nodes where it is healthy |
| `new` | The node gets no new copies until it is healthy. Copies that already belong to the node start after 5 minutes anyway |
| `always` | Nothing else starts without it, also after a reboot. For strict compliance; a bad version plus a reboot then means an outage |

A gate never stops or evicts a running copy. If one `NodeService` would close more than 10% of a group's open nodes, no further nodes are closed and an alarm is raised.

### Room and cost
- The scheduler reserves room for all matching NodeServices first. The same calculation is used when choosing the size of a new node.
- They live in their own memory and CPU branch on the node. One that exceeds its limit is killed alone. They are never evicted to make room for ordinary copies.
- The plan shows the multiplied cost. All NodeServices together give a warning above 10% of a node and fail above 20%. The limit is a guardrail the owner can change.
- If a full node has no room, the plan names the copies that must move. They move under the disruption limits of their `Service`.

### Host access
Nothing is granted by default, and copies without host access run in a user namespace.

| Request | Gives | The plan says |
|---|---|---|
| `copies: read` | Names, labels and state of copies on this node, from the node agent's local socket | – |
| `processes: read` / `control` | See, or trace and signal, every process | reads other workloads / **equals root** |
| `network: capture` / `host` | Read packets, or use the node's own network | reads other workloads / can act as the node |
| `files: [{path, mode}]` | Host paths | depends on path; writing **equals root** |
| `kernel: observe` / `modify` | eBPF tracing, or eBPF on network and security hooks | reads everything, secrets included / **equals root** |
| `devices: […]` | Named devices | per device |
| `root: true` | Everything; many vendor agents ask for it | **equals root** |

**Approval.** Host access is added trust, so it follows the rule for trust: a `HostAccessGrant` in the root repository, with signatures (two by default). It names the namespace, image repository and signer, access and nodes. After that, new versions inside the grant deploy on merge. Asking for more fails the plan and names the missing grant. `exec` into a copy needs the same access as the copy has. A missing or unreadable grant blocks new versions but stops nothing that runs. Only an explicit revoke does.

```
+ NodeService/runtime-guard  /platform/security     new, 412 of 431 nodes
    host access   see processes, observe the kernel    grant security-agents, signed by 2
    can read      everything on these nodes, secrets included
    equals root   no
    cost          412 × 200m CPU, 512 MiB = 82 CPUs, 206 GiB
    no room       6 nodes: 9 copies of Service/shop move first
    unreachable   19 nodes: will start when they return
    not covered   Service/web on Cloud Run
```

### Stopping a bad version
The controller holds which version belongs to which set of nodes. The rollout workflow only moves nodes from one set to the next.

| Wave | Nodes | Stops at | Watch |
|---|---|---|---|
| Trial | One per kind of node (group, architecture, kernel), at most 10. The plan lists kinds not covered | 1 failure | 30 min |
| First zone, start | 5% of one zone | 1 failure | 30 min |
| First zone, rest | at most 10% at once | over 1%, at least 1 | 60 min |
| Every further zone | one zone after the other | same | 15 min |

For 5,000 nodes in three zones this takes about 4 hours *(est., 3 minutes per batch)*. Kubernetes' default of one node at a time would take 3.5 days at a minute each. Group order can be set, so staging or edge goes first or last. Installations are separate; their pins do that job.

- **The agent's own health is not enough.** Each wave compares updated nodes with nodes still waiting: lost nodes, restarts and readiness of *other* copies, and the response time of the core. No data counts as a failure.
- **Every start has a random delay**, and the image is downloaded before the switch.
- **A configuration or secret version goes through the same waves.** The operation *roll out now* shortens the watches to 5 minutes but never skips the trial nodes.
- **One node-level change at a time.** NodeServices, the node agent, the node image and drains share one limit per group, so ten agents cannot each take 10%.
- Going back restarts copies, so healthy nodes go back within the same limit. Broken nodes go back at once, by themselves.

### The node undoes it alone
A bad agent can break the network it needs for its own rollback. So the node does not wait for an order.

1. Before the switch, the node has the old image on disk and records a baseline: core, gateway and DNS reachable, other copies ready.
2. After the switch, the new version is on trial for 2 minutes.
3. If it is unhealthy, or the node is worse than its baseline, the node returns to the last proven version, remembers the rejection and reports it when it can.
4. The trial is written to disk first. If the node reboots during it, it starts with the old version. If that also fails, copies with host access stay off, the rest of the node starts, and an alarm is raised. With `gate: always` the rest of the node stays off too.

This does not help if the kernel hangs without rebooting, so nodes need a hardware or virtual watchdog. Host changes such as files, eBPF programs or firewall rules can survive a rollback. The node agent restores its own network state; for other leftovers the rollback ends with a planned reboot.

### Local address
Each `NodeService` with ports gets one virtual address that is the same on every node of the cell. The node's own network sends it to the local copy and never to another node. `uses` delivers it like any other address. If the local copy is down, the connection is refused at once. Unix sockets are delivered as a file, for programs that check who is calling. During an overlapping update new connections go to the new copy once it is healthy. Host ports are not needed.

### Nodes that leave, return or have slow links
- A node that was unreachable before the rollout does not count against any limit. One that disappears *after* getting the new version counts as a failure.
- A wave needs 80% of its nodes reachable, otherwise it waits. Otherwise it finishes with "19 waiting".
- A returning node goes straight to the last proven version, also after weeks, skipping those in between. Returns are spread out.
- Download and switch are separate. `downloadRate` limits the first, interrupted downloads resume, and `window` limits the second to allowed hours.

## 7. Operations

| Day | Operation | Effect | Data loss |
|---|---|---|---|
| 1 | create, or import a DaemonSet from a chart | spec; waves as for a new version. Import proposes the grant it needs | no |
| 1 | revoke a host access grant | spec; copies stop in waves | no |
| 2 | roll out, roll back, roll out now | spec | no |
| 2 | pause; leave one node out | expiring claim | no |
| 2 | restart | status only, in waves | no |
| 2 | exec | session, recorded | no |
| 2 | drain a node | belongs to the node. NodeServices stop last and are not started again until the drain ends | no |
| 3 | delete | spec; in waves, refused while something `uses` it. Ends with a list per node, offline ones included | `keep` directories. Declared as scratch, so no signature |
| 3 | replace by a sidecar or a cloud feature | new resource and proposed cutover | no |

## 8. Swapping the class

*Live* between nodes of any origin: the new nodes start their copies, the old ones stop last. Moving to a platform without nodes is a *planned migration* decided by `withoutNodes`. `keep` directories start empty.

## 9. When things fail

| Failure | What happens |
|---|---|
| Copy crashes | Restarted on the node with growing delay. The node stays open unless gated |
| Core or Git down | Nodes continue and can still undo a trial. No new wave starts |
| Node reboots while cut off | Starts NodeServices from disk, then its other copies |
| Registry down | Waves wait at the download. Old and new images are pinned on disk |
| Selection suddenly matches nothing, or shrinks by over 10% without nodes leaving | Held: copies keep running until a person confirms it in a plan |
| Agent overloads a neighbour | Own limits apply; the wave comparison stops the rollout |
| Second bad version on top of a broken one | Obeys the waves as well |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| A systemd security update removed the network plugin's routes. About 60% of instances in all regions were hit, on several clouds. An unattended systemd update broke DNS on AKS nodes in the same way in 2022 | [Datadog 2023](https://datadoghq.com/blog/engineering/2023-03-08-deep-dive-into-platform-level-recovery), [Azure 2022](https://www.itnews.com.au/news/outage-for-ubuntu-users-on-azure-584656) (press) | One shared limit and one set of waves for everything that changes on a node, including the image. The node agent restores its own routes |
| The sensor was released in stages, its content files were not. A bad file was live for 78 minutes and put machines in boot loops. Cloudflare pushed a bad generated file to all machines, and 17 days later a setting through a system that "does not perform gradual rollouts" | [CrowdStrike 2024](https://www.crowdstrike.com/en-us/blog/falcon-content-update-preliminary-post-incident-report/), Cloudflare [Nov](https://blog.cloudflare.com/18-november-2025-outage/) and [Dec 2025](https://blog.cloudflare.com/5-december-2025-outage/) | Configuration is a version and takes the same waves. No shortcut skips the trial nodes. The trial is remembered across a reboot |
| A new telemetry agent overloaded the API servers of large clusters. Staging was too small to show it, DNS caches hid it, and the overloaded API blocked its removal | [OpenAI 2024](https://status.openai.com/incidents/ctrsv3lwd797/write-up) | Agents get no access to the core by default; they ask the local node agent about their neighbours. Core response time stops a wave. Long watches. Nodes roll back alone |
| Restarting everywhere at once created a "herd effect" that stretched recovery in one region to about 2 h 40 min | [Google 2025](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW) | Random delay on every start, return and catch-up |
| An upgrade removed a node label. Selectors for route reflectors matched nothing, and the network collapsed for over 5 hours | [Reddit 2023](https://geek-cookbook.funkypenguin.co.nz/blog/2023/03/24/post-mortem-reddit-pi-day-kube-1.25/) (copy quoting Reddit) | Typed selection; an unknown group is a plan error; a sudden empty match is held |
| Broken or disconnected nodes use up `maxUnavailable`, and the rollout hangs. The controller keeps recreating copies on nodes that are shutting down; still open | Kubernetes [#138240](https://github.com/kubernetes/kubernetes/issues/138240), [#122912](https://github.com/kubernetes/kubernetes/issues/122912); [Alibaba ACK Edge](https://help.aliyun.com/en/ack/ack-edge/user-guide/daemonset-upgrade-model) | Unreachable, draining and failed are counted apart. The node runs its own list |
| New nodes were too small for the agents that had to run there. Raising priority evicted other work. One size for 2 to 192 CPUs wasted memory on small nodes and ran out on large ones | [Karpenter #2751](https://github.com/aws/karpenter-provider-aws/issues/2751), [fleet report 2026](https://securityboulevard.com/2026/12/one-daemonset-doesnt-fit-all-right-sizing-node-agents-with-karpenter/) | Room is reserved before anything else and counts when buying nodes. `sizes` in one object |
| AWS made every daemon critical at first: if it fails, the machine is drained and replaced. Five months later it added non-critical ones. Settings left out of an update silently return to their defaults | ECS [daemons](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/managed-daemons.html), [updates](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/managed-daemons-create-manage.html), [Sept 2026](https://aws.amazon.com/about-aws/whats-new/2026/09/ecs-managed-daemons-non-critical/) | `gate: none` by default, and a failing agent never drains a node. Our ECS class always sends every setting |
| Startup taints keep work off unready nodes, but block autoscalers, miss copies after a reboot, or evict everything when they return | [Cilium](https://docs.cilium.io/en/stable/installation/taints/), [Node Readiness Controller](https://kubernetes.io/blog/2026/02/03/introducing-node-readiness-controller/) | The gate is part of scheduling and of the node's start order, not a label that is added and removed. It never evicts |
| A security agent's cleanup deleted the network plugin's eBPF filters and pods lost their network | [Datadog 2022](https://www.datadoghq.com/blog/engineering/ebpf-workload-protection-lessons/) | `kernel: modify` is shown as equal to root. Waves check the neighbours, not only the agent |
| Malware running inside a cluster created a privileged DaemonSet that wiped and rebooted every node | [Aikido 2026](https://aikido.dev/blog/teampcp-stage-payload-canisterworm-iran) | Permission to deploy is not permission to touch the host. That takes a signed grant tied to an image signer |

I found no public report about a faulty EKS add-on update. The OpenAI, Datadog and Karpenter cases cover the same class of failure.

## 11. Prior art read

Kubernetes at `1218fe6`, enhancements at `c8f520d`. The others are documentation only.

| Source | Take | Differ |
|---|---|---|
| `pkg/controller/daemon/update.go` | Old copies keep running until their turn | Lines 96–103 and 128 replace every *unavailable* old copy without any limit, so a second bad version reaches all broken nodes at once. Ours obeys the waves. No zones or groups exist there |
| `pkg/controller/daemon/daemon_controller.go`, `util/daemonset_util.go` | Agents stay on unhealthy and closed nodes | 250 creations per round and fixed tolerations, against a list that the node runs itself |
| KEP-1591 surge | Overlap, and its conflict with host ports | Overlap is the default where possible |
| KEP-2086 local traffic | Never leave the node | Refuse instead of drop; one fixed address instead of an option on a balanced one |
| KEP-5894 system partition (alpha) | Own resource branch | From the start |
| KEP-5683 lifecycle conditions (alpha) | Separate shutdown and maintenance from failure | Known to the node, not published for others to interpret |
| KEP-279 self-labelling nodes | Nodes may not label themselves | same |
| [ECS Managed Daemons](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/managed-daemons-task-definitions.html) | Start first; one fixed local address for all nodes | No machine replacement, trial nodes first |
| [GKE Autopilot allowlists](https://docs.cloud.google.com/kubernetes-engine/docs/reference/crds/workloadallowlist) | Match image, paths, capabilities and digests; approved at organisation level | Short list of named accesses instead of a copy of the Pod spec |
| [Nomad 1.11 system jobs](https://developer.hashicorp.com/nomad/docs/job-specification/update) | Trial on a percentage of nodes | One per *kind* of node; new nodes get the proven version instead of waiting |
| [Junos confirmed commit](https://networkingdocs.hpe.com/documentation/us/en/software/junos/junos-xml-protocol/topics/task/junos-xml-protocol-configuration-committing-with-confirmation.html) | Undo alone unless confirmed | The node confirms by its own checks |

## 12. Hardest problems and cost

1. **Judging "worse than before".** Waves compare nodes that differ in load, so some rollouts will stop for nothing. I accept that; a person can continue.
2. **Vendor agents that update themselves** or load content from their maker. kermanich cannot see it. Root file systems are read-only by default and `NetworkPolicy` can close the channel, but some vendors will refuse that setup.
3. **Undoing host changes.** Only a reboot is certain.
4. **`kernel: observe` without full privileges** on Linux 6.12. eBPF tokens look right and need a prototype.
5. **Rule of one node-level change at a time** slows urgent patches. *Roll out now* helps, but ten agents still queue.

Cost: waves, trial and boot guard are most of the work and are needed for the node agent anyway *(est.: two thirds shared)*.

## 13. Needs from others

- **Nodes (no design yet):** groups, zones and labels owned by the control plane; which namespaces may use which groups; drain state; the shared limit for node-level changes; node image and agent releases with the same trial and undo; a watchdog.
- **`Pod`:** no host access outside `NodeService`; user namespaces by default; containers that start first and stop last, for `sidecar`.
- **`Service`:** accept an extra container from a `NodeService`; place copies only where a used `NodeService` is healthy.
- **`NetworkPolicy`:** `uses` also covers the local address; rules for copies on the host network.
- **`Domain`:** a name that means "the copy on this node" on every node.
- **`Registry`:** image signatures that a grant can name, resumable downloads with a rate limit, and a cache per site.
- **`Identity`, `Secret`:** certificates and values that still work after weeks offline, and quick renewal on return.
- **`Telemetry`:** per-node comparison for waves, held by the cell and not by an outside system.
- **Core:** stop and rollback orders travel ahead of bulk traffic; a limit on requests per identity.

## 14. Open questions

1. **Nodes have no owner in the README.** Groups, labels, drains and releases of image and agent are used by almost every design. *Recommended: add a `Node` / `NodeGroup` design before this one is built.*
2. **Own type or a mode of `Service`?** *Recommended: own type with shared rollout code, for the reasons in section 1.*
3. **Who owns host access?** The README gives all security settings to `Pod`. *Recommended: `Pod` owns what a container may do to itself, `NodeService` alone owns access to the host.*
4. **Two signatures for every host access grant, also for `copies: read`?** *Recommended: no signature for `copies: read` inside the own namespace, signatures for everything else.*
5. **Should `gate: always` exist?** It can turn a bad agent into an outage. *Recommended: yes, but only if the guardrails of the namespace allow it, because some compliance rules demand it.*
