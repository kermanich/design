# Lightweight Rust Linux node runtime: scope, reuse and realistic savings (state: 19 Dec 2026)

Conventions: "k8s@1218fe6" = kubernetes/kubernetes commit `1218fe6f` of 2026-12-19 (1.38 changelog present), read from source. Line counts are my own `cloc`/`wc` runs. **[blog]** = single non-primary benchmark. **[calc]** = my arithmetic.

## 10 most decision-relevant findings

1. **A pure event-driven node agent is the wrong target.** Kubernetes tried it: Evented PLEG went alpha (1.26) to beta, then was [reverted to alpha "due to a known issue"](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/CHANGELOG/CHANGELOG-1.30.md). The rewritten KEP says kubelet state must "not depend on an edge-triggered stream"; events are now only hints that trigger a fresh read, and the 1 s relist stays ([KEP-3386](https://github.com/kubernetes/enhancements/blob/master/keps/sig-node/3386-kubelet-evented-pleg/README.md)). Use streams for latency and level-triggered reconciliation for correctness.
2. **Savings are real on small or dense nodes and negligible on large ones.** GKE's current reservation is min(old formula, 15 MiB x maxPods + 500 MiB) + a 100 MiB eviction buffer, which I assume is additive ([GKE](https://docs.cloud.google.com/kubernetes-engine/docs/concepts/plan-node-sizes?hl=en)). At 110 pods that is 13.7% of a 16 GiB node but 3.4% of 64 GiB and 0.9% of 256 GiB [calc]. Average cluster utilisation is 8% CPU and 20% memory ([Cast AI, Apr 2026, vendor data](https://cast.ai/blog/2026-state-of-kubernetes-resource-optimization-cpu-at-8-memory-at-20-and-getting-worse/)), so bin-packing and rightsizing are worth far more than agent footprint.
3. **The clearest memory win is the per-pod process.** Go shim 11.02 MB RSS vs Rust shim 3.45 MB ([rust-extensions](https://github.com/containerd/rust-extensions/blob/main/crates/runc-shim/README.md), containerd 1.6.8); conmon-rs needs about 3 MiB RSS, of which only about 0.5 MiB is private ([conmon-rs](https://github.com/containers/conmon-rs/blob/main/docs/troubleshooting.md)).
4. **Do not write a new low-level container executor.** runc, crun and youki all shipped high-severity escapes in 2025-26, often the same bug class. Reuse `libcontainer` (youki 0.8.0) or crun behind a trait.
5. **The hidden scope is the kubelet, not the runtime.** `pkg/kubelet` is 81.5k lines of non-test Go plus 192k lines of tests (k8s@1218fe6). Resource management alone (`cm/`) is about 30k raw lines.
6. **Networking is the largest single component.** Cilium's `bpf/` is about 65.6k lines of C and headers, and six datapath-related Go packages add about 82k. Start with nftables load balancing plus native routing; make the eBPF datapath a later, separate component.
7. **Aya cannot yet be the only eBPF toolchain.** Rust cannot emit CO-RE relocations ([FOSDEM, Jan 2026](https://archive.fosdem.org/2026/events/attachments/T7LDUJ-aya/slides/267117/aya-2026_dixkcsr.pdf)); the [tracking issue](https://github.com/aya-rs/aya/issues/349) is still open. Write kernel programs in C, load them from Rust.
8. **Kernel floor: 6.12 LTS minimum, 6.18 LTS recommended.** 6.12 gives sched_ext and file-backed EROFS on top of tcx, netkit and BPF token; 6.15 adds exit status through pidfd, which makes a shim-less design practical.
9. **Kubernetes conformance is all-or-nothing and mostly not about the node.** 467 tests, every one driven through the Kubernetes API; CNCF requires passing all. Do not make it a goal. A CRI endpoint is a cheap, bounded alternative (46 RPCs, existing `critest`).
10. **Existing CSI drivers are usable without Kubernetes, with per-driver testing.** Nomad does it. Speak CSI gRPC directly and reimplement the sidecar logic; do not design a new storage ABI first.

## 1. Baselines: what do today's agents cost, and how much could a rewrite save?

### Takeaway
A full 110-pod node carries roughly 1-2 GiB of infrastructure memory and low single-digit CPU percent. A good rewrite could plausibly return 0.4-0.85 GiB on such a node, which matters for edge, small and very dense nodes. It is not a cloud-bill argument.

### Cited Findings

| Component | Measured | Setup and caveat |
|---|---|---|
| k3s agent (kubelet + containerd + proxy + CNI) | 275 MB, 3% of a core | p95, k3s 1.26.5, Xeon 8375C ([k3s](https://docs.k3s.io/reference/resource-profiling)). Old version |
| Same on Raspberry Pi 4 | 268 MB, 5-10% of a core | Page contradicts itself on CPU ([k3s](https://docs.k3s.io/reference/resource-profiling)) |
| Go shim vs Rust shim, per pod | 11.02 vs 3.45 MB RSS; 1,106 vs 345 MB at 100 pods | 2022-era containerd 1.6.8; summed RSS double-counts shared pages ([rust-extensions](https://github.com/containerd/rust-extensions/blob/main/crates/runc-shim/README.md)) |
| Idle runc pod, total host memory | 5.3 MiB | Drop in MemAvailable, containerd 2.4.1, runc 1.5.2, kernel 7.0 ([computingforgeeks](https://computingforgeeks.com/?p=179575)) [blog] |
| gVisor / Kata+QEMU per pod | 30.9 / 179.9 MiB | Same nested-VM test [blog] |
| Cilium agent | avg 438, max 573 MiB; up to 462.7 MiB BPF maps | 1,000 nodes, 50k pods, **Kubernetes 1.18, 2020** ([Cilium](https://docs.cilium.io/en/stable/operations/performance/scalability/report/)) |
| Firecracker VMM | <=5 MiB overhead; <=125 ms to guest init | 1 vCPU, 128 MiB guest, CI-enforced spec ([spec](https://raw.githubusercontent.com/firecracker-microvm/firecracker/main/SPECIFICATION.md)) |

- Upstream's own regression ceilings are loose: kubelet 200 MiB and runtime 400 MiB RSS at 10 pods — [resource_usage_test.go](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/test/e2e_node/resource_usage_test.go). These are test limits, not measurements.
- EKS-style reservation is 255 MiB + 11 MiB per pod, about 1.5 GiB at 110 pods — [LearnKube](https://learnkube.com/allocatable-resources) (secondary source).

**Pod start latency**
- The Kubernetes SLO is p99 <=5 s for stateless pods, excluding image pull and init containers — [SIG Scalability](https://raw.githubusercontent.com/kubernetes/community/master/sig-scalability/slos/pod_startup_latency.md).
- Create-to-Ready with a cached image: 0.84 s median, 0.86 s p95 on k3s 1.37.1 — [computingforgeeks](https://computingforgeeks.com/?p=179575) [blog].
- GKE, with DRA network driver: p50 1.8 s, p90 2.1 s, p99 2.3 s over 100 events — [arXiv 2506.23628](https://arxiv.org/html/2506.23628v1).
- The OCI executor is a small part: create+start+delete is 47 ms (crun 1.15), 112 ms (youki 0.3.3), 225 ms (runc 1.1.7) — [youki README](https://github.com/youki-dev/youki/blob/main/README.md). Namespace creation is about 8 ms — [arXiv 2602.15214](https://arxiv.org/html/2602.15214v1).
- Image pull dominates cold starts: a 1.3 GB image drops from about 20 s to 2.8 s with SOCI lazy loading; above 80% access density a parallel full pull is faster — [arXiv 2607.06868](https://arxiv.org/abs/2607.06868).
- Under concurrency, kernel locks dominate:
  - Networking adds up to 263% to start time at 400 concurrent secure containers, mainly through the global RTNL mutex; pre-created pooled devices helped — [Liu et al., 2024](https://liu445126256.github.io/files/2024CNICMP.pdf).
  - Netflix stalled nodes at about 100 containers of 50 layers, 20,200 mount operations, on the global mount lock. Mapping the layers' parent directory made it O(1) per container — [Netflix](https://noise.getoto.net/2026/03/01/mount-mayhem-at-netflix-scaling-containers-on-modern-cpus/).
- A single kubelet function in 1.33 raised kubelet CPU by about 30% and pod-ready latency from 2 s to 3 s — [Red Hat](https://developers.redhat.com/articles/2025/10/20/case-study-kubelet-regression-openshift).

**Pod density**
- Upstream's guidance is 110 pods per node — [Kubernetes docs source](https://raw.githubusercontent.com/kubernetes/website/main/content/en/docs/setup/best-practices/cluster-large.md). OpenShift tested 2,500 on 56-core, 512 GB hosts; 2,750 failed, with an overloaded Open vSwitch the likely cause — [Red Hat](https://www.redhat.com/en/blog/running-2500-pods-per-node-on-ocp-4.13). So 110 is a convention plus addressing and network-agent limits, not a kernel limit.

### Inferences
- Reservation share at 110 pods with GKE's formula, including the 100 MiB eviction buffer [calc]:

| Node | Memory reserved | CPU reserved |
|---|---|---|
| 2 vCPU / 8 GiB | 23.7% | 3.5% |
| 4 / 16 | 13.7% | 2.0% |
| 16 / 64 | 3.4% | 0.7% |
| 64 / 256 | 0.9% | 0.4% |

- Rough current stack at 110 pods from the figures above: 110 x 5.3 MiB + about 275 MB agent = about 0.83 GiB, or about 1.25 GiB with a Cilium agent (mixed versions and setups). Suggested target (not evidence): <=100 MiB fixed for all agents, <=1 MiB private monitor memory per pod, <1% of a core idle. Since each pod's own process and kernel objects remain (I assume 2 MiB), that lands near 0.4 GiB and saves about 0.4-0.85 GiB: 2.5-5% of a 16 GiB node, 0.6-1.3% of 64 GiB [calc]. Logging and monitoring agents are untouched.
- With a cached image, at most about 0.8 s per pod start is available to win. Better returns: one EROFS mount per image instead of N overlay layers, pooled network devices, and bounded concurrency per lock-heavy stage.

### Gaps
- No reliable current figures for kubelet, containerd, CRI-O, kube-proxy or Calico idle memory. Published numbers are old, vendor blogs, or contradict each other. **Measure these first on the target kernel (PSS, not RSS).**
- No primary source for current k0s worker usage.

## 2. Runtimes: what is reusable?

### Takeaway
Reuse the executor, the VMM and the Wasm engine. Build the supervisor, image store and pod lifecycle. I found no production Rust kubelet; two attempts stopped.

### Cited Findings
Versions and dates are from the GitHub releases API on 2026-12-19.

| Project | Latest | Language | Verdict |
|---|---|---|---|
| [youki/libcontainer](https://github.com/youki-dev/youki) | 0.8.0, 2026-11-23 | Rust | Reuse as library. Pre-1.0 with breaking changes; [listed adopters](https://github.com/youki-dev/youki/blob/main/docs/src/community/adopters_and_use_cases.md) are rk8s, runwasi, SpinKube |
| [crun](https://github.com/containers/crun) | 1.32, 2026-12-18 | C | Good first executor: fastest in the benchmark above, but many 2026 advisories |
| [conmon-rs](https://github.com/containers/conmon-rs) | 1.2.3, 2026-11-13 | Rust | Pod-level monitor used by CRI-O: logs, attach, OOM detection, exit codes. Reuse or copy the design |
| [rust-extensions](https://github.com/containerd/rust-extensions) | runc-shim 0.3.0, 2026-12-18 | Rust | Only useful if containerd stays |
| [Firecracker](https://github.com/firecracker-microvm/firecracker) | 1.19.0, 2026-12-17 | Rust | Production-grade, minimal devices |
| [Cloud Hypervisor](https://github.com/cloud-hypervisor/cloud-hypervisor) | 55.0, 2026-11-19 | Rust | VMM behind [AKS pod sandboxing](https://katacontainers.io/blog/kata-containers-on-aks/) |
| [Kata](https://github.com/kata-containers/kata-containers) | 4.5.0, 2026-12-18 | Rust runtime | Rust runtime is default since 4.0 ([secondary](https://vercel.com/i/kata-containers)) |
| [libkrun](https://github.com/containers/libkrun) | 2.0.0, 2026-12-17 | Rust | Embeddable VMM library; not evaluated in depth |
| [runwasi](https://github.com/containerd/runwasi) / [Wasmtime](https://github.com/bytecodealliance/wasmtime) | 0.6.1 shim / 51.0.2 | Rust | Wasmtime directly; runwasi is containerd-specific |

- Executor security is permanent work. runc had three high-severity escapes on 2025-11-05 and more in Nov and Dec 2026 — [runc advisories](https://github.com/opencontainers/runc/security/advisories). youki had the same procfs/masked-path class (CVE-2025-62596, CVE-2025-62161) and CVE-2025-54867 — [youki advisories](https://github.com/youki-dev/youki/security/advisories). crun published a high one, CVE-2026-133553, on 2026-12-18 — [crun advisories](https://github.com/containers/crun/security/advisories). These are path-race logic bugs, so Rust does not prevent them.
- Krustlet is "currently not actively maintained" — [README](https://github.com/krustlet/krustlet). Stackable's systemd-based Rust agent is [archived](https://github.com/stackabletech/agent). [rk8s](https://github.com/rk8s-dev/rk8s) (585 stars, last push 2026-10-05) is a live Rust, CRI-style attempt worth reading.
- Edera considered a kubelet rewrite and argues the value is in splitting trust domains, because the kubelet both parses untrusted input and holds full host privilege — [Edera](https://dev.to/edera/disaggregated-kubernetes-3m3m).

**Lessons from operators**
- Fly.io: each worker owns its own state with no global scheduler. Operations are finite state machines logged step by step to BoltDB, so frequent agent deploys resume cleanly. Before a redesign there was no real contract between host agent and in-VM init — [Fly.io](https://fly.io/blog/the-exit-interview-jp.md).
- AWS: Fargate launched 18.4 million tasks per day during Prime Day 2025 ([arXiv](https://arxiv.org/abs/2607.06868)); Lambda loads images up to 10 GiB on demand and starts in as little as 50 ms ([arXiv](https://arxiv.org/abs/2305.13162)).
- Bottlerocket (A/B partitions) and Talos (next image booted whole) both ship the OS as an image with rollback and no SSH — [Sidero Labs](https://www.siderolabs.com/blog/bottlerocket-vs-talos) (Talos vendor).
- Nomad's `exec2` driver isolates ordinary processes with Landlock, cgroup v2 and `unshare`, with no image — [HashiCorp](https://developer.hashicorp.com/nomad/plugins/drivers/exec2).

### Inferences
- **Shim-less design.** Let a tiny per-node holder process (or the existing PID 1) own container pidfds, stdio and cgroup fds, while the larger agent restarts freely. Linux 6.15 lets a pidfd holder read the exit code after reaping (`PIDFD_INFO_EXIT`, [absent in 6.14](https://raw.githubusercontent.com/torvalds/linux/v6.14/include/uapi/linux/pidfd.h), [present in 6.15](https://raw.githubusercontent.com/torvalds/linux/v6.15/include/uapi/linux/pidfd.h); I checked the headers, not the behaviour, so prototype it). The trade-off is blast radius: one holder crash affects every pod, against one pod for a shim. If that is unacceptable, use conmon-rs-style per-pod monitors at about 0.5 MiB private each.
- Offer two isolation classes from day one behind one "sandbox" trait: namespaces, and microVM. Retrofitting VMs into a namespace-only model is what forced containerd's Sandbox API ([stable in 2.0](https://containerd.io/docs/2.3/sandbox-api/)).

### Gaps
- I did not inspect the author's own PID 1 / CRI code (no path was given), so reuse of it is unassessed.
- No independent 2026 benchmark of youki 0.8 against crun 1.32, and no large-scale production user of youki found.

## 3. What a kubelet rewrite tends to forget

### Takeaway
Treat this table as the acceptance list. [test/e2e_node](https://github.com/kubernetes/kubernetes/tree/1218fe6f204864a91b1ab0f6bf2bc542d9365518/test/e2e_node) (89 test files) is the best free specification of node behaviour.

### Cited Findings
Paths are under [`pkg/kubelet/` at k8s@1218fe6](https://github.com/kubernetes/kubernetes/tree/1218fe6f204864a91b1ab0f6bf2bc542d9365518/pkg/kubelet).

| Duty | What is easy to miss | Source |
|---|---|---|
| Pod sync order | Sandbox changes, kills, sandbox, resize, ephemeral, init, then normal containers | `kuberuntime/kuberuntime_manager.go` (`SyncPod`) |
| Sidecars and termination | Sidecars wait for main containers to exit, within the shared grace period | `kuberuntime/kuberuntime_termination_order.go` |
| Eviction | Separate signals for memory, nodefs, imagefs, containerfs (bytes and inodes) and PIDs; 10 s loop | `eviction/api/types.go`, `kubelet.go` |
| Image GC | High/low watermarks, max age, 5 min loop, separate container GC each minute | `images/image_gc_manager.go` |
| Image access control | Records which credentials pulled an image, so another tenant cannot reuse it | `images/pullmanager/` |
| Dead-container retention | Exited containers act as tombstones; deleting early loses status | `pleg/generic.go`, `kuberuntime/kuberuntime_gc.go` |
| Agent restart | Rebuilds volume state from disk; cleans orphaned pods and their directories | `volumemanager/reconciler/reconstruct.go`, `kubelet_volumes.go` |
| Status after agent restart | Restarting the agent must not change pod status (old behaviour deprecated in 1.35) | `ChangeContainerStatusOnKubeletRestart` in `pkg/features` |
| Reboot | Compares stored and current boot ID; emits one event | `nodestatus/setters.go` |
| CPU pinning state | Checkpointed; kubelet refuses to start if it cannot restore the file | `cm/cpumanager/state/state_checkpoint.go` |
| NUMA, memory, devices | CPU, memory, device and DRA managers must agree through a topology manager | `cm/` (about 30k lines) |
| Probes | Random start jitter to avoid a thundering herd; on-hold after failure | `prober/worker.go` |
| OOM priority | Agent -999, guaranteed -997, best-effort +1000 | `qos/policy.go` |
| Logs | Rotation, compression, reopen handshake, retention | `logs/container_log_manager.go` |
| Node shutdown | systemd-logind inhibitor lock. **With a custom PID 1 you must replace this** | `nodeshutdown/systemd/inhibit_linux.go` |
| Static pods | Local manifests with "mirror" objects; needed to self-host the control plane | `pod/mirror_client.go` |
| Crash backoff | Separate container and image backoff; cap now configurable | `kubelet.go` |
| User namespaces | Unique, non-overlapping ID ranges per pod | `userns/` |

- Maturity as of 1.38 ([kube_features.go](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/pkg/features/kube_features.go)): user namespaces GA in 1.36; PSI metrics GA in 1.36; pod-level resources and their in-place resize GA in 1.38. Container checkpoint is still beta and graceful node shutdown has been beta since 1.21, a sign both are hard.

### Inferences
- The minimum credible v1 covers: sync order, init/sidecars, probes, termination, logs, image GC, eviction, agent-restart recovery, exec and port-forward. Defer CPU/NUMA managers, checkpoint/restore and DRA, but reserve their API fields.
- Persist a per-pod state machine locally (the Fly.io pattern) and always re-derive actual state from cgroupfs, pidfds and mountinfo after a restart.

### Gaps
- Volume propagation and attach/mount ordering were located in source but not traced in detail.

## 4. Linux features: versions and risk

### Takeaway
Ship your own kernel on 6.18 LTS where you control the image, and refuse to start below 6.12. On 14 Dec 2026, stable was 7.3.9 and the newest LTS lines were 6.18.68 and 6.12.122 ([kernel.org](https://www.kernel.org/releases.json)).

### Cited Findings

| Feature | Needs | Risk and note |
|---|---|---|
| New mount API; `pidfd_open` | [5.2](https://raw.githubusercontent.com/torvalds/linux/v5.2/arch/x86/entry/syscalls/syscall_64.tbl); [5.3](https://raw.githubusercontent.com/torvalds/linux/v5.3/arch/x86/entry/syscalls/syscall_64.tbl) | Low |
| `CLONE_INTO_CGROUP` | [5.7](https://man7.org/linux/man-pages/man2/clone.2.html) | Low |
| `cgroup.kill` | [5.14](https://raw.githubusercontent.com/torvalds/linux/v5.14/Documentation/admin-guide/cgroup-v2.rst) | Low. Atomic subtree kill |
| PSI | [4.20](https://raw.githubusercontent.com/torvalds/linux/v4.20/Documentation/admin-guide/cgroup-v2.rst) | Low. Use for eviction |
| Idmapped mounts | [5.12; erofs 5.19, tmpfs 6.3](https://man7.org/linux/man-pages/man2/mount_setattr.2.html) | Medium. Per-layer mounts caused the Netflix stall. Pods need [6.3+](https://kubernetes.io/docs/concepts/workloads/pods/user-namespaces/) |
| Landlock | [5.13; TCP rules from ABI 4](https://man7.org/linux/man-pages/man7/landlock.7.html) | Low as defence in depth; query the ABI at runtime |
| BPF LSM | [5.7](https://docs.ebpf.io/linux/program-type/BPF_PROG_TYPE_LSM/) | Medium. Verifier variation |
| tcx / netkit | [6.6 / 6.7](https://docs.ebpf.io/linux/program-type/BPF_PROG_TYPE_SCHED_CLS/) | tcx low; netkit medium (Cilium requires [6.8](https://docs.cilium.io/en/latest/operations/system_requirements/)) |
| BPF token; BPF arena | [6.9](https://docs.ebpf.io/linux/concepts/token/); [6.9 UAPI](https://raw.githubusercontent.com/torvalds/linux/v6.9/include/uapi/linux/bpf.h) | Medium. Token suits delegated plugins |
| sched_ext | [6.12](https://docs.ebpf.io/linux/program-type/BPF_PROG_TYPE_STRUCT_OPS/sched_ext_ops/) | Optional. Kernel [falls back](https://docs.kernel.org/7.3/scheduler/sched-ext.html) to the fair scheduler on error or stall; Meta [cut p99 ads latency 28%](https://engineering.fb.com/2026/07/13/ml-applications/modernizing-the-meta-ads-service-with-an-open-source-kernel-scheduler/), but that is workload tuning |
| EROFS images | 5.4; [file-backed mounts 6.12](https://containerd.io/docs/2.3/snapshotters/erofs/) | Low. Supports fs-verity and dm-verity; containerd's snapshotter is prior art |
| Lazy pull | [fanotify pre-content hooks, 6.14](https://raw.githubusercontent.com/torvalds/linux/v6.14/include/uapi/linux/fanotify.h) | High. **EROFS-over-fscache was [removed for 7.2](https://github.com/torvalds/linux/commit/c37460cd9b2f)**; do not build on it |
| io_uring | — | High for workloads. Seccomp [cannot inspect its operations](https://lwn.net/Articles/1054225/), so containerd 2.0 [removed it from the default profile](https://containerd.io/docs/2.3/containerd-2.0/). A BPF filter interface is in the [7.0 UAPI](https://raw.githubusercontent.com/torvalds/linux/v7.0/include/uapi/linux/io_uring.h) |

### Inferences
- Build on: pidfd, clone3, cgroup v2 + PSI + `cgroup.kill`, new mount API, user namespaces on by default, EROFS + verity, Landlock on the agent's own processes, tcx.
- Keep optional: sched_ext, arena, lazy pull, io_uring inside the agent (it buys little at this I/O rate and is blocked on many hosts).
- Dropping systemd means owning: shutdown inhibition, journald-equivalent logging, device events, time sync, cgroup delegation and fd-store semantics. Keep the agent runnable under systemd too, or it cannot be adopted on existing distributions.

### Gaps
- Seccomp user-notify and composefs were not checked beyond general documentation.

## 5. Networking

### Takeaway
Ship nftables + native/cloud routing + WireGuard first. Treat an eBPF datapath as its own long-running component with a kernel test matrix.

### Cited Findings
- nftables mode needs kernel 5.13; lookup is roughly O(1), and updates scale with the number of changed services. At 30,000 services its p99 beats iptables' p01 — [Kubernetes blog](https://kubernetes.io/blog/2025/02/28/nftables-kube-proxy/). IPVS was deprecated in 1.35 with removal planned for 1.40, and nftables is described as slightly faster — [Kubernetes blog, Nov 2026](https://kubernetes.io/blog/2026/11/16/ipvs-removal/).
- kube-proxy itself is only 13k lines of non-test Go, with 36k lines of tests (k8s@1218fe6), so a Rust nftables equivalent is tractable.
- Size of Cilium (1.20.6 current, `main` measured 2026-12-18): 65.6k lines of C and headers in `bpf/`; Go packages datapath 31.6k, policy 15.6k, loadbalancer 13.0k, maps 10.9k, endpoint 8.5k, ipcache 2.5k — [cilium/cilium](https://github.com/cilium/cilium). It has 45 published advisories, 10 of them high or critical — [advisories](https://github.com/cilium/cilium/security/advisories).
- Cilium's BPF code is dual-licensed GPL-2.0-only or BSD-2-Clause — [bpf/COPYING](https://github.com/cilium/cilium/blob/main/bpf/COPYING), so reuse is legally easy.
- VXLAN costs 50 bytes of MTU per packet; native routing avoids it — [Cilium](https://docs.cilium.io/en/latest/network/concepts/routing/).
- ByteDance reported up to 10% gains from netkit over veth — [The New Stack](https://thenewstack.io/bytedance-to-network-a-million-containers-with-netkit/) (secondary).

**Rust eBPF state**
- Aya [0.16.0](https://docs.rs/crate/aya/0.16.0) (2026-10-28); tcx works. struct_ops ([#1495](https://github.com/aya-rs/aya/issues/1495)) and netkit ([#1957](https://github.com/aya-rs/aya/issues/1957)) support are still open pull requests, and I found no BPF-token support in the source. Named adopters at FOSDEM were Anza and mitmproxy.
- [libbpf-rs](https://github.com/libbpf/libbpf-rs) 0.28.0 (2026-12-14) wraps C libbpf with C kernel programs, so CO-RE works.

**Production incidents**
- Datadog, March 2023: a systemd update made systemd-networkd delete Cilium's routing state on restart, cutting off 50-60% of production nodes — [Datadog](https://www.datadoghq.com/blog/2023-03-08-multiregion-infrastructure-connectivity-issue.md).
- Datadog, 2022: its tc cleanup removed Cilium's filters because both used handle `0:1`, breaking pod connectivity — [Datadog](https://datadoghq.com/blog/engineering/ebpf-workload-protection-lessons). tcx links avoid this class.
- Adyen, published July 2026 (Cilium 1.16.5): the conntrack GC interval auto-scaled towards 12 h, the table grew to 7-16M entries, and each endpoint creation scanned it under a global mutex for up to 80 s, so pods failed to start — [Adyen](https://adyen.com/knowledge-hub/inside-cilium-cni-solving-kubernetes-pod-setup-timeouts).

### Inferences
- Reusing Cilium programs piecemeal is legal but impractical: they depend on its agent's map layouts and generated configuration. Running Cilium whole, as an optional plugin, is the realistic reuse.
- Design rules from the incidents: own your routes and rules explicitly and re-assert them, use link-based attachment, never scan global maps in the pod-create path, put hard bounds on every auto-tuned interval, and export map fill levels.
- Make identity, not IP, the policy key from the start. IPv6-first internally removes the IPAM density limit, with IPv4 at the edges.

### Gaps
- No trustworthy numeric comparison of native, VXLAN and WireGuard throughput with netkit on 6.x kernels.
- Cloud VPC integration (ENI, alias IP) was not researched in depth.

## 6. Plugins

### Takeaway
Use long-lived, separate, least-privilege processes speaking a versioned protobuf API over Unix sockets, exchanging file descriptors. Reserve WebAssembly for pure logic.

### Cited Findings
- CNI: typical deployments are a shim executable calling a daemon, which adds latency and API lookups during pod start and fails when the daemon restarts. CNI also cannot influence scheduling — [arXiv 2506.23628](https://arxiv.org/html/2506.23628v1). CNI 2.0 over gRPC had no owner in the [Feb 2025 notes](https://hackmd.io/@squeed/cni-meeting-notes); current status unverified.
- Device plugins only advertise counts; DRA publishes attributes and passes configuration to the driver — [arXiv 2506.23628](https://arxiv.org/html/2506.23628v1).
- NRI is the closest existing model: long-lived daemons, ttRPC over UDS, mutate-then-validate. But it is still labelled draft, and socket access equals root with no granular control — [NRI README](https://github.com/containerd/nri).
- CSI without Kubernetes: Nomad runs controller plugins as a service and node plugins on each client, but warns that some vendors call the Kubernetes API or deviate from the spec — [Nomad](https://developer.hashicorp.com/nomad/docs/architecture/storage/csi). The EBS driver prefers instance metadata and falls back to the Kubernetes API — [AWS](https://docs.aws.amazon.com/us_us/eks/latest/userguide/ebs-csi.html).
- WASI 0.3.0 shipped 2026-06-11 with native async — [wasi.dev](https://wasi.dev/releases/wasi-p3). Threading is [still in progress](https://rust-lang.github.io/rust-project-goals/2026/wasm-components.html).

### Inferences
- Contract: the plugin declares capabilities; the agent sends desired state and the plugin streams observed state; every call is idempotent with an operation ID; the agent opens namespaces and mounts and passes fds, so most plugins need no `CAP_SYS_ADMIN`. Confine each plugin with its own cgroup, Landlock rules and, where needed, a BPF token.
- WASM fits admission, IPAM policy, config translation and log filters. It does not fit network, storage or device plugins, which need netlink, mounts, ioctls and BPF.
- Avoid `dlopen` plugins: Rust has no stable ABI, and one crash takes down the agent.
- Compatibility adapters, in order of value: CSI client, CDI spec reader (GPU vendors already ship it), CNI exec shim.
- CSI support means rebuilding provisioner, attacher, resizer and snapshotter logic in the control plane. That is more work than the node calls.

### Gaps
- No published list of CSI drivers verified without Kubernetes; test the top drivers directly. CDI internals were not researched.

## 7. Compatibility

### Takeaway
OCI images and registries: mandatory. CRI server: yes, as a test harness and migration bridge. Full Kubernetes API compatibility: a different product; leave it out of the node's scope.

### Cited Findings
- The conformance suite has 467 tests (k8s@1218fe6, [conformance.yaml](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/test/conformance/testdata/conformance.yaml)): node 105, api-machinery 104, storage 91, apps 60, network 47, auth 27, cli 17, scheduling 11, instrumentation 4, architecture 1.
- Certification requires passing all the self-tests; I found no partial tier — [CNCF terms](https://github.com/cncf/k8s-conformance/blob/master/terms-conditions/Certified_Kubernetes_Terms.md).
- The CRI has 46 RPCs in [api.proto](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/staging/src/k8s.io/cri-api/pkg/apis/runtime/v1/api.proto), and `critest` validates a runtime without any Kubernetes components — [cri-tools](https://github.com/kubernetes-sigs/cri-tools/blob/master/docs/validation.md).

### Inferences
- About 168 tests (36%) live in `test/e2e/common/{node,storage,network}` and mostly exercise node behaviour. That is the ceiling a node rewrite influences, and even those need a Kubernetes API server to run. The remaining 64% is control-plane work. Helm charts and operators need that API surface, not a compatible node.
- Best sequence: (1) runtime with a CRI server, proven by `critest` and by a stock kubelet on a real cluster; (2) native agent replaces the kubelet for the new control plane; (3) optionally, import a documented subset of the Pod spec. Step 1 gives real workloads and honest side-by-side measurements before any kubelet logic is written.

### Gaps
- `critest` case count and the pass rate of any Rust runtime were not determined.

## 8. Recommended scope (synthesis; all inference)

| Build | Reuse | Defer or drop |
|---|---|---|
| Node agent: persisted per-pod state machines, periodic resync, event hints | `libcontainer` or crun as executor | Own OCI executor |
| Holder process for pidfds, stdio and logs | Firecracker or Cloud Hypervisor for the microVM class | Own VMM |
| EROFS + verity image store with parallel pull | Wasmtime for logic plugins | Lazy pulling |
| nftables service LB, WireGuard, native routing | libbpf-rs + C programs; Cilium as optional plugin | Own full eBPF datapath in v1 |
| Plugin API over UDS with fd passing; CSI client | CSI drivers, CDI specs | New storage ABI, dlopen plugins |
| CRI server | `critest`, scenarios from `e2e_node` | Kubernetes conformance |

**Phase 0 gate:** on one fixed kernel and instance type, measure PSS, CPU and p50/p99 start latency at 0, 30, 110 and 250 pods for kubelet + containerd + Cilium, k3s, and a prototype (crun + holder). If the prototype does not save at least about 0.5 GiB at 110 pods or halve cached-image start latency, justify the custom node by security, statically typed contracts or edge use, not by resources.
