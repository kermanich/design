# Pod

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

`Pod` is the template for one running copy: one main program, plus optional helper containers that share its node, network address and fate. It is `spec.pod` in the four workload types and is never created directly.

**It is not:**
- aware of other copies. Their number, spreading, rollout and traffic belong to the workload.
- a place for restart policy or run-time limits. A `Service` always restarts and a `Job` decides by exit code.
- a way to reach the host. Only [`NodeService`](node-service.md) has that, through its own `hostAccess` block.
- protected from being stopped. Any copy can be stopped at any time with only its grace period as warning. No field prevents it.

## 2. Contract

- **Image:** OCI image-spec 1.1.1 and distribution-spec 1.1.1. **Execution:** OCI runtime-spec 1.3 ([release notices](https://opencontainers.org/release-notices/overview/)).
- **Process:** arguments, environment, files, TCP/UDP ports, a stop signal, an exit code. Logs go to standard output and error.
- **Connections:** the file layout of [Service Binding 1.1](https://servicebinding.io/spec/core/1.1.0/).

## 3. Example

```yaml
kind: Service
name: shop
spec:
  pod:
    containers:
      main:
        image: ghcr.io/acme/shop@sha256:9f3c…
        ports: {http: 8080}
        resources: {cpu: 500m, memory: 512Mi}
        checks: {ready: {http: /ready}}
  uses:
    - {ref: Postgres/orders, as: DB}
```

This already runs as non-root in its own user namespace, with a read-only root, no capabilities and filtered system calls.

A larger one, showing only `pod` and `uses`:

```yaml
pod:
  containers:
    proxy:
      role: sidecar
      image: ghcr.io/acme/proxy@sha256:77ab…
      ports: {admin: 9901}
      resources: {cpu: 100m, memory: 128Mi}
      checks: {started: {http: /ready, port: admin}}
    fetch-model:
      role: setup
      after: [proxy]
      image: ghcr.io/acme/fetch@sha256:12cd…
      resources: {cpu: 1, memory: 256Mi}
      scratch: {/models: {name: models, size: 20Gi}}
    main:
      image: ghcr.io/acme/infer@sha256:e01f…
      user: 10001
      env:
        GOMAXPROCS: {self: cpu}
        DATABASE_URL: {from: Postgres/orders, key: uri}   # the plan shows "secret in environment"
      ports: {http: 8080}
      scratch: {/models: {name: models}}
      resources:
        cpu: 2
        memory: 8Gi
        network: 500Mbit
        devices: {gpu: {type: nvidia.gpu, count: 1, where: {memory: 24Gi}}}
      checks:
        started: {http: /started, within: 5m}
        stuck: {http: /alive}
      stop: {grace: 60s}
      relax:
        - {allow: writable-root, reason: vendor library writes next to itself}
  priority: high
uses:
  - {ref: Postgres/orders, as: DB}
  - {ref: Config/switches, at: /etc/infer/live, onChange: {reload: {signal: SIGHUP}}}
  - {ref: Volume/results, at: /data}
```

## 4. Fields

"Version" means a new workload version that rolls out. "In place" means no restart; the workload controller still goes copy by copy and stops if copies become unhealthy.

### Containers
`containers` is a map, so a target can override one field of a package. Exactly one is called `main`.

| Field | Meaning | Default | Change |
|---|---|---|---|
| `role` | `setup` runs to exit 0 before `main`. `sidecar` starts before `main` and stops after it | – | version |
| `after` | names to wait for: a `setup` to finish, a `sidecar` to pass `started` | `main` waits for all others | version |
| `image` | must carry a digest. The formatter turns a tag into one before the commit | required | version |
| `command`, `args`, `workdir`, `user` | override the image | from the image | version |
| `env` | name → text, `{from, key}`, or `{self}`: `name`, `version`, `address`, `node`, `zone`, `cpu`, `memory` | none | version |
| `files` | path → inline content, in the format of [`Config`](config.md) | none | version |
| `ports` | name → number, or `{port, protocol}` | none, TCP | version |
| `scratch` | path → size, optionally in memory. The same `name` in two containers shares it. Lost with the copy | `/tmp`, 64Mi | version |
| `resources` | see below | `memory` is required | in place, `devices`: version |
| `checks` | see below | see below | in place |
| `stop` | `grace`, `signal`, and `before`, a call made first | 30s, image's signal | in place |
| `quiesce` | calls before and after a `Volume` snapshot, with a time limit | none, 10s | in place |
| `relax` | safety defaults switched off, each with a reason | none | version |
| `init` | our small PID 1 forwards signals and collects dead children | `true` | version |

### Whole Pod
`uses` is defined here but written next to `pod`, because grants and `NetworkPolicy` read it too.

| Field | Meaning | Default | Change |
|---|---|---|---|
| `uses` | dependencies: `ref` or `image`, plus `as`, `at`, `in`, `only`, `onChange`, `version` | none | version |
| `identity` | who the Pod is | its own, named after the workload | version |
| `isolation` | `standard` or `strong` | `standard`, or the namespace's minimum | version |
| `nodes` | allowed node groups and CPU types | any that fits the image | version |
| `priority` | `low`, `normal`, `high`, `critical`. `critical` needs a grant | `normal` | in place |

### Resources
Amounts are per container and add up to the Pod.

- **`memory` is one number: reserved and maximum.** Reservations never exceed the node, so one Pod cannot push another out of memory. The whole container is killed when it passes its own limit, and the status says `out of memory`, not "137". Cost: peak memory is paid for all the time.
- **`cpu` is reserved, and idle CPU may be used on top.** There is no cap unless `cpuMax` is set. Cost: a program that reads the machine's core count starts too many threads, so `{self: cpu}` exists, and the importer adds it for Go.
- **Countable things.** `network` is reserved by the scheduler and enforced on outgoing traffic. `devices` name a published device type, and `where` is checked against that type's attributes, because a count alone cannot say "24 GiB". `disk` covers logs and scratch. `processes` defaults to 4,096 *(estimate)*.
- **Charged without being asked:** one address slot, and the overhead of `strong`.
- **Resizing in place:** CPU always. Memory up, if the node has room; otherwise the workload moves the copy. Memory down, only after reclaiming below the new limit; if that fails, the old limit stays and the status says so. `resize: restart` is for programs that read their memory size at start.

### Checks
A check is one of `http`, `grpc`, `tcp` or `exec`, with `port`, `every`, `timeout` and `failures`. `StatefulService` questions and `Config` reloads use the same type.

| Check | Failure means | Default |
|---|---|---|
| `started` | not up within `within` (5m): restart | a TCP connection to the first port; without ports, running for 10s |
| `ready` | no new traffic. Never a restart | same as `started`; every 5s, timeout 3s, 3 failures |
| `stuck` | restart the container | **off.** When set: every 10s, timeout 10s, 6 failures |

`stuck` has four brakes, because restarting is the wrong answer to overload:
1. The plan refuses a `stuck` check identical to `ready`.
2. It pauses while the kernel reports that the node itself is short of CPU, memory or disk.
3. After one such restart, the next may come after 5, 10, then 20 minutes.
4. `hold` switches it off during an incident.

### Safety defaults
`relax` is the only way out. Every entry needs a reason, appears as its own plan line, and can be forbidden by a namespace guardrail.

| `allow` | What it gives |
|---|---|
| `root-user` | root inside the user namespace, with the six capabilities that root images need to change owner and user |
| `writable-root` | a writable image layer, counted against `disk` |
| `capability: NET_RAW`, `NET_ADMIN` or `SYS_PTRACE` | valid inside the Pod only |
| `gain-privileges` | setuid programs work |
| `syscalls: io-uring` or `nested-containers` | a wider system call filter |

- **None of these reaches the host.** Ports below 1024 need no entry.
- **An image that runs as root fails the plan**, which suggests `user: <number>` or `root-user`. Cost: many public images need one extra line.

### How values appear inside

| Source | Variables | Files |
|---|---|---|
| `uses` with `as: DB` | `DB_HOST`, `DB_PORT`, `DB_USERNAME`, `DB_PASSWORD_FILE` | `$SERVICE_BINDING_ROOT/db/` |
| `Config`, `Secret` | with `as`; secret values only through an explicit `env` entry | with `at` |
| `Volume`, image as data | – | with `at` |
| `Identity` | paths that the cloud SDKs expect | certificate and token |

- Only `main` receives them, unless `in` names other containers.
- **A copy sees one set of values for its whole life.** A new `Config`, `Secret` or password is a new version and rolls out. The old password is withdrawn only after the last copy using it is gone.
- **Two exceptions:** `onChange: reload` replaces files in place, and identity files are always renewed in place, because they live for hours.
- There is no kermanich API credential in a Pod unless it is granted.

## 5. Classes

`Pod` has no class of its own; the workload's class decides. Every class restarts a crashed program in place (`survives: process`). Anything more is the workload's promise.

| | Implementation | Smallest size |
|---|---|---|
| `dev` | the same agent, in a small Linux VM on a Mac. Memory is a cap, not a reservation | about 3 MiB per Pod *(estimate)* |
| Own nodes, `production` | section 6 | about 3 MiB; `strong` about 40–70 MiB *(estimate)* |
| AWS | ECS on Fargate | [0.25 vCPU, 512 MiB](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/fargate-tasks-services.html) |
| Google | Cloud Run | 1 vCPU with CPU always allocated (tf-google lists 1, 2, 4, 6, 8) |
| Azure | Container Apps | [0.25 vCPU, 0.5 GiB](https://learn.microsoft.com/en-us/azure/container-apps/containers) |

### What maps to the clouds

| Field | ECS on Fargate | Cloud Run | Container Apps |
|---|---|---|---|
| CPU type | x86, ARM | x86 only | x86 only |
| `resources` | task size, rounded up to fixed steps | per container | fixed steps, 2 GiB per vCPU on Consumption |
| `setup` | `dependsOn: SUCCESS`, at most 120s | **no** | init containers |
| `sidecar` before `main` | `dependsOn: HEALTHY` | `depends_on` | **no order** |
| `started`, `stuck` | one command check; our checker binary is added to the image | HTTP, gRPC; TCP for `started` only | HTTP, TCP |
| `ready` | the load balancer's check | HTTP, gRPC | HTTP, TCP |
| `stop.grace` | [at most 120s](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task_definition_parameters.html) | [fixed at 10s](https://docs.cloud.google.com/run/docs/container-contract) | 30s unless set |
| read-only root, no capabilities | yes; only `SYS_PTRACE` can be added | no such fields | no such fields |
| `isolation: strong` | [own kernel](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/AWS_Fargate.html), always | [VM boundary](https://docs.cloud.google.com/run/docs/securing/security), always | not documented, counted as `standard` |
| secrets as files | helper sidecar | secret volume, pinned to a version | secret volume, a new name per version |
| `devices` | no GPU | GPU | GPU profiles |
| `network`, `processes`, `nodes` | no | no | no |

- **A field the user wrote that cannot be kept fails the plan.** A default that cannot be enforced is shown as "not enforced on this class".
- Moving to a cloud also removes spare CPU: there, `cpu` is a hard size.

## 6. How it works on our own nodes

**Start.** The agent writes the assignment to its local store, verifies the image, creates the namespaces, mounts files, then starts containers in `after` order. youki's `libcontainer` does the low-level part behind a replaceable interface. Secret variables never reach its on-disk configuration.

**Holder.** One small process per Pod keeps its logs, exit codes and process handles, as conmon-rs does, so the agent can be upgraded without touching a Pod. One holder per node would be cheaper, but its crash would hit every Pod. Logs stay on disk until delivered, within `disk`.

**Checks and sessions** each get their own control group, which is emptied when they end or time out, so they leave no children behind.

**Crash.** Restart after 1, 2, 4 seconds and so on up to 60, with jitter, reset after 10 quiet minutes. After five crashes in a row the whole Pod is rebuilt with empty scratch, and the workload is told, because the node may be at fault. The last output is kept.

**Stop**, in this order:
1. The agent reports "leaving". `Service` removes the copy from load balancing. The program keeps serving.
2. The agent waits until callers have confirmed, at most 10 seconds.
3. `stop.before`, then the stop signal to `main`. Both share `grace`.
4. Sidecars stop in reverse order, with 10 seconds of their own.
5. Whatever is left is killed. "Gone" is reported only when the control group is empty, which `StatefulService` needs as proof.

**Isolation.** `standard` shares the node's kernel. `strong` gives the Pod its own kernel in a Firecracker microVM, so a kernel bug alone does not give an attacker the node.
- The node must offer KVM: bare metal, or a VM with nested virtualisation, which [EC2 supports on listed Intel types](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html). If no node can, the plan fails. It is never silently weakened.
- No GPU in the first version: device passthrough arrived only in [Firecracker 1.19](https://github.com/firecracker-microvm/firecracker/blob/main/CHANGELOG.md), released on 2026-12-17.

**Control plane down.** The local store holds everything needed to start the Pod again: assignment, image, files, secrets sealed to the node, volume attachments, addresses. Restarts and node reboots need nobody, without a time limit. Not possible meanwhile: new copies elsewhere, rollouts, sessions through the core. A copy with a single-writer `Volume` starts after a reboot only if its fencing check passes.

## 7. Operations

They act on one copy. None loses data outside scratch, so none needs a signature.

| Day | Operation | Effect |
|---|---|---|
| 1 | import a Kubernetes Pod template; what does not translate is listed | changes the spec |
| 2 | resize | changes the spec, in place |
| 2 | restart a container; replace the copy | acts |
| 2 | `hold` for a time: no `stuck` restarts, no rebuild after crashes | expiring claim |
| 2 | `logs`, `exec`, `port-forward`, `debug` | opens a session |
| 3 | `portable`: which fields block which cloud | reads |

**Sessions** are resources with an owner, a reason and an end (1 hour by default).
- `exec` runs a command in a container as its own user. `debug` adds a temporary container with tools that sees the target's processes and files. It has its own memory, so it cannot push the program over its limit, and **it disappears with the session**.
- The core checks the right and issues a short-lived ticket; the traffic goes to the node. The node attaches the session number to the control group, where the program cannot change it, so security tools can match commands to people.
- The copy is marked "touched by a person". A namespace can demand that touched copies are replaced afterwards.
- With the core down, a node administrator can open a local session, which is logged on the node and reported later.
- **`debug --twin`** starts an extra copy of the same version that takes no traffic, with a writable root and tools. On ECS it is the only way that keeps production copies read-only. A twin has real credentials, so it needs the same right as `exec`.

## 8. Swapping the class

Live: the workload starts copies on the new class and moves traffic. Scratch is not migrated. The plan lists fields that stop working, the size after rounding up, and the shorter grace period.

## 9. When things fail

| Failure | Result |
|---|---|
| Program crashes | restarted on the node, by the node |
| Out of memory | that container only, with the reason in the status |
| Node short of disk | `low` copies go first, then those over their `disk`; images are cleaned before any copy is touched |
| Agent crashes or is upgraded | Pods keep running |
| Node reboots without a control plane | all its Pods start from the local store |
| Image registry down | running and restarting copies are fine; their images are never cleaned up |
| Secret or identity cannot be renewed | old files stay, an alarm is raised, the program is not stopped |
| Check never answers | counts as failed, never as healthy |
| Node returns after its copies were replaced elsewhere | surplus copies are stopped |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Containers with CPU limits were throttled far below the limit, partly by a kernel bug. Buffer removed limits and a page became 22 times faster. Earlier, unlimited containers had driven nodes to NotReady | [#67577](https://github.com/kubernetes/kubernetes/issues/67577), [Buffer](https://erickhun.com/posts/kubernetes-faster-services-no-cpu-limits/) | no cap by default; the agent and system have their own guaranteed CPU and memory |
| Go derives its thread count from a CPU limit and cannot see a request, so a 2-CPU program on 128 cores starts far too many threads | [Go blog](https://go.dev/blog/container-aware-gomaxprocs) | `{self: cpu}` |
| A log forwarder without limits drove nodes out of memory. AWS advises requests equal to limits for memory, and no CPU limit | [Blue Matador](https://www.bluematador.com/blog/post-mortem-kubernetes-node-oom), [EKS guide](https://docs.aws.amazon.com/eks/latest/best-practices/data-plane.html) | one memory number, required for sidecars too |
| Health checks that test a shared database or Redis take down every copy at once, and liveness restarts ignore disruption budgets. During an incident, loosening a check still means replacing the Pod | [Zalando engineer's blog](https://srcco.de/posts/kubernetes-liveness-probes-are-dangerous.html), KEP-6318 | `stuck` is off, has brakes, and checks change in place |
| 502 errors on deploys, because endpoint removal and SIGTERM happen at the same time. The cure was a sleep, later built into Kubernetes. ECS removes the target first | [write-up](https://philpearl.github.io/post/k8s_ingress/), KEP-3960, [ECS lifecycle](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task-lifecycle-explanation.html) | removal is confirmed before the signal |
| Exec checks left zombie processes. The maintainers' answer: the image's first process must collect them | [Red Hat bug](https://bugzilla.redhat.com/show_bug.cgi?id=1967808) | our PID 1 by default; a control group per check; a process limit |
| runc escapes in 2024 and 2025. One worked through `exec`, with no workaround except not using it. For another, runc strongly recommends user namespaces, which block its worst effects | [CVE-2024-21626](https://github.com/opencontainers/runc/security/advisories/GHSA-xr7r-f8xq-vfvv), [CVE-2025-31133](https://github.com/opencontainers/runc/security/advisories/GHSA-9493-h29p-rfm2) | user namespaces always on; in `strong`, sessions run inside the guest |
| A node that reboots while cut off starts none of its Pods, because kubelet asks the API server what to run | [EKS guide, scenario 5](https://docs.aws.amazon.com/eks/latest/best-practices/hybrid-nodes-kubernetes-pod-failover.html) | the local store |
| AWS us-east-1, October 2025: running EC2 instances stayed healthy, but container launches failed for 14.5 hours. On ECS, restarting a container in place is off by default | [AWS report](https://aws.amazon.com/message/101925/), [ECS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/container-restart-policy.html) | the ECS class always turns in-place restart on, so a crash does not need a launch |
| Fargate retires running tasks, 7 to 14 days after notice, without opt-out. Container Apps on Consumption has no maintenance window | [AWS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task-maintenance.html), [Azure](https://learn.microsoft.com/en-us/azure/container-apps/planned-maintenance) | no "do not disturb" field; the plan warns about a single copy |
| Cloud Run gives CPU only during requests by default, so background work and telemetry agents freeze | [Google](https://docs.cloud.google.com/run/docs/configuring/billing-settings) | we always ask for CPU all the time. Cost: idle instances are billed in full |
| Grafana Cloud, July 2019: pods with a new default priority pushed out production pods that had none yet, one after another | [post-mortem](https://grafana.com/blog/2019/07/24/how-a-production-outage-was-caused-using-kubernetes-pod-priorities/) | four fixed levels, a constant default, and only `low` copies are ever displaced |
| ECS Exec needs a writable root file system, must be switched on before the task starts, and runs as root | [AWS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/ecs-exec.html) | `debug --twin` |

The health check and 502 entries are engineers' blogs, not formal reports. We found no company post-mortem that blames an exec check for a node failure.

## 11. Prior art read

Kubernetes is commit `1218fe6f`, enhancements `c8f520d6`.

| Source | Take | Do differently |
|---|---|---|
| kubernetes `core/v1/types.go`: 45 `PodSpec` and 26 `Container` fields | shared network, scratch, in-place resize, images as data | drop pull policy, tolerations, priority numbers, service links (on by default, line 4744), host switches |
| same, line 5821: debug containers "may not be removed or restarted" | the idea of a tools container | it ends with its session |
| `kubelet/config/apiserver.go` | – | assignments come from disk first, then from the core |
| `kuberuntime_termination_order.go`, KEP-753 | sidecars stop last, in reverse | sidecars get their own time. In Kubernetes they share the grace period and may be left with 2s |
| `defaults.go:281` | the three check types | a 1s timeout is too short as a default |
| KEP-1287 (stable 1.35) | refuse to shrink memory below use | reclaim first, then lower the limit |
| KEP-2837 (pod-level resources, stable 1.38) | – | amounts per container. A shared pool lets a leaking sidecar take the main program's memory |
| KEP-127 (stable 1.36) | user namespaces | always on, not opt-in |
| KEP-4603 | 1s to 60s restart delay, still alpha there | our default |
| KEP-6035 | link a session to the audit log | attached by the node, not an environment variable |
| KEP-5972 (containers added to a running Pod, alpha) | – | not supported; it would end "one version, one content" |
| youki `76d26874`, conmon-rs `1605b2c0` | `libcontainer`; one monitor per Pod, about 0.5 MiB private memory | not used as whole programs |
| cfn-schemas `aws-ecs-taskdefinition`, tf-google `e0751db1`, azure-rest-api-specs `da3bbe59` (2026-07-01) | the mapping in section 5 | – |

## 12. Hardest problems and cost

1. **Confirming removal from load balancing** without asking every node in a cell. The 10-second limit keeps a wrong answer cheap.
2. **Shrinking memory safely.** Use can still grow between the check and the new limit.
3. **NFS with user namespaces.** The Linux NFS client [does not support the needed ID mapping](https://kubernetes.io/docs/concepts/workloads/pods/user-namespaces/). Such volumes need `strong`, where the guest mounts them, or a server that maps all access to one user.
4. **Container escapes are permanent work**, whatever the language: youki had the same class of bugs as runc ([notes](../research/node_runtime.md)). Fast node patching matters more than the choice of executor.
5. **Root images.** If most imports need `root-user`, people stop reading the line. Measure this on real charts early.

Most of the work is the agent: start and stop order, local store and recovery. `strong` is roughly a third on top *(estimate)*.

## 13. Needs from others

- **`Service`:** confirm within 10 seconds that a copy gets no new traffic, also with the core down. Keep sending traffic when nearly all copies are unready at once, because then the check is probably wrong. Allow a twin outside load balancing.
- **`Secret` and data resources:** old credentials stay valid until no copy holds them; an encrypted copy on the node.
- **`Identity`:** renewal, or long enough validity, while the core is down.
- **`Volume`:** a fencing check the node can do alone; a choice for NFS (section 12).
- **`Registry`:** the image's user and CPU types readable during the plan; adding our checker binary as a layer, as `Config` does with files.
- **`Telemetry`:** never block a program's output; drop and count instead.
- **Core:** displace only `low` copies; count address slots and devices; session tickets.
- **Nodes have no design.** Groups, the system reservation, patching and KVM offers need an owner.

## 14. Open questions

1. **One memory number, no overbooking?** It ends neighbour kills and costs density. *Recommended: yes, and build automatic sizing early.*
2. **Host access only in `NodeService`?** The README gives all security settings to `Pod`. *Recommended: yes, as `node-service.md` proposes. Then no `Service` or `Job` can ever reach the host.*
3. **Passwords as files by default?** Many programs want one variable and need an extra `env` line. *Recommended: yes. The line makes the exposure visible.*
4. **gVisor as a third isolation level, for nodes without KVM?** It is a second security engine, in Go, with its own compatibility gaps. *Recommended: no, until customers show such nodes.*
5. **A cloud that cannot enforce a default, such as the read-only root on Cloud Run: warn or fail?** *Recommended: warn, and let a namespace guardrail turn it into a failure.*
