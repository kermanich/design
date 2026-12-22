# Volume

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

> **Decided since: no DRBD (2026-12-19), and Ceph after NFS and AWS disks (2026-12-21).** The class `ceph` puts a volume on a [Ceph cluster that you already run](https://github.com/kermanich/core/blob/main/spec10-ceph.md), and it survives the loss of its machine. kermanich does not install Ceph yet, and the class `replicated` is not built. `shared` begins with an NFS server that you already run. The table of promises below still shows the earlier plan. Where this document explains DRBD, read it as the reasons and rules we compared. The rules for cut-off, encryption and growing stay valid.

## 1. What it is

`Volume` is storage that outlives the copy using it. It has two modes:

- **`disk`** (default): a block device with a filesystem, written by **one copy** at a time.
- **`shared`**: a directory that many copies mount over NFS.

**It is not:**
- scratch space. That belongs to the `Pod` and dies with the copy.
- a way to make a database highly available. `Postgres`, `Stream` and `Bucket` replicate themselves on class `local`.
- a backup. A snapshot sits on the same disks as the data.

**The model is one object.** Kubernetes needs a claim, a volume, two kinds of class, an attachment and three snapshot objects. Splitting claim from volume leaked disks for years, because the order in which the two were deleted decided whether the disk went too ([KEP-2644](https://github.com/kubernetes/enhancements/tree/c8f520d6740301c38bc10bd590eebdaded25a627/keps/sig-storage/2644-honor-pv-reclaim-policy)).

| Kubernetes | Here |
|---|---|
| PersistentVolumeClaim, PersistentVolume | `Volume` |
| StorageClass, VolumeAttributesClass | the class (data), plus `performance` on the object |
| VolumeAttachment | a row: node, copy, writer number |
| VolumeSnapshot, its content and class | rows under the volume: `Volume/uploads@2026-12-19T02:00Z` |
| Access modes | `mode` |

**Why one type and not two:** size, snapshots, backup, deletion and cost work the same way, and a `Pod` mounts both alike. A class that has no `shared` implementation fails the plan. In Kubernetes such a claim just stays pending.

## 2. Contract

- **`disk`:** a Linux filesystem, `ext4` or `xfs`, or a raw block device. A completed `fsync` is on stable storage everywhere the class promises.
- **`shared`:** POSIX files over NFSv4.1. Locks are advisory. Another client sees a change after the writer closes the file and the reader opens it.
- **One writer** means one copy, not one node. Kubernetes' ReadWriteOnce let two pods on one node write together, and needed a fourth mode to fix it ([KEP-2485](https://github.com/kubernetes/enhancements/tree/c8f520d6740301c38bc10bd590eebdaded25a627/keps/sig-storage/2485-read-write-once-pod-pv-access-mode)).

## 3. Example

```yaml
kind: Volume
name: uploads
spec:
  size: 20Gi
```

```yaml
# in the workload
uses:
  - {ref: Volume/uploads, at: /data}
```

With more control:

```yaml
kind: Volume
name: gitea-data
spec:
  requires: {survives: machine}
  size: 100Gi
  maxSize: 500Gi                    # grows by itself up to here
  snapshots: {every: 6h, keep: 3d}
  backup: {to: Bucket/backups, every: 24h, keep: 30d}
  provider:
    aws.ebs: {type: io2, iops: 12000}
```

`StatefulService` creates one `Volume` per copy from a template and never deletes one.

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `mode` | `disk` or `shared` | `disk` | refused; copy into a new volume |
| `size` | at least this much | required | grows online; smaller is refused |
| `maxSize` | grow by 20% or more when 80% full | off | in place |
| `filesystem` | `ext4`, `xfs`, `none` (raw) | `ext4` | refused |
| `performance` | `iops`, `throughput` | from class | in place, subject to cloud limits |
| `encryption.key` | `Secret` or cloud key that wraps the volume's key | class key | own nodes: in place. Clouds: migration |
| `snapshots` | schedule and age | class: daily, 7 days | in place; keeping less **loses data** |
| `backup` | `Bucket`, schedule, age | class | in place; keeping less or switching off **loses data** |
| `from` | snapshot, backup or volume to start from | empty | read once at creation, ignored later |
| `keepAfterDelete` | time to undo a delete | 7 days | in place; applies to future deletes |

- `size` is a floor, so automatic growth never shows up as drift that someone "fixes" by shrinking.
- `from` is ignored after creation, because Terraform users lost restored databases when that field changed ([notes](../research/commands_ledger_day2.md)).
- Encryption is always on.

## 5. Classes

### Own hardware: the options

| Option | Licence, health in December 2026 | Cost per node | Verdict |
|---|---|---|---|
| **Local disks** (LVM) | in the kernel | none | **use**, for engines that replicate themselves |
| **DRBD 9**, driven by us | GPL-2.0 kernel module, one vendor (LINBIT). [9.3.5](https://github.com/LINBIT/drbd/blob/b85d6fd444480f63070f8003b288151af0a9eb11/ChangeLog) of 2026-11-17. The rework is [queued for Linux 7.5](https://git.kernel.org/pub/scm/linux/kernel/git/axboe/linux.git/commit/?h=for-7.5/drbd&id=28528f9c58dca69b99afa308e9e0f5b64693d7a2), not released | [about 32 MiB per TiB](https://linbit.com/drbd-user-guide/drbd-guide-9_0-en/), no daemon | **default** for `replicated`, after the gate below |
| LINSTOR | GPL-3.0, [active](https://github.com/LINBIT/linstor-server/releases) | Java controller and agents | not used: it would be a second control plane. We copy its rules |
| **Ceph** | LGPL-2.1/3, [21.2.1](https://docs.ceph.com/en/latest/releases/) of 2026-12-16, largest user base | [4 GiB per disk, 5 GiB per monitor, 10 Gb/s or more](https://docs.ceph.com/en/tentacle/start/hardware-recommendations/) | **connect to an existing cluster**; we do not run one |
| Longhorn | Apache-2.0, [1.13.1](https://longhorn.io/docs/1.13.1/important-notes/) of 2026-12-15 | 4 CPUs and 4 GiB; its V2 engine wants 2 more cores and 2 GiB of huge pages | no: needs a Kubernetes API. Its current notes still warn of corruption in V2 |
| Mayastor (OpenEBS) | Apache-2.0, [2.12.2](https://github.com/openebs/mayastor/releases) of 2026-10-06 | [2 cores, 1 GiB, and 2 GiB of huge pages](https://github.com/openebs/website/blob/5b100100d789b5e93303ebb7c2d7e4d452e06663/docs/main/quickstart-guide/prerequisites.md) | no: too heavy for small nodes, smaller user base |
| **Arrays** (NVMe over Fabrics, iSCSI) | standard protocols | none | **use** volumes an administrator prepared; no vendor-specific provisioning |

**Why DRBD before Ceph:** it needs three machines and almost no memory. Each volume fails alone instead of with a whole cluster. Both replicas are ordinary local volumes that can be read without any of our software. It also stops an isolated writer by itself (section 6). **What it costs:** one vendor, an extra kernel module until Linux 7.5 is common, whole copies only, and no volume larger than one machine.

**The gate:** DRBD's own change log lists fixes for silent data divergence, or for writes that never reached a replica, in every release from April to November 2026. So `replicated` is marked `production` only after a pinned version passes our fault test: checksummed writes under partitions, power loss and disk removal. If it fails, Ceph becomes the default.

**We refuse to build** our own replication, distributed storage or filesystem, two-machine "high availability" without a third vote, and block devices with several writers.

### Promises

| Class | Implementation | `survives` | Data lost after that | Downtime |
|---|---|---|---|---|
| `dev` | local volume | `process` | none | restart |
| `local` (production, for self-replicating engines) | LVM on local disks | `process` | none; **everything since the last backup if the machine dies** | restart |
| `replicated` (production) | Ceph block device, 3 copies | `machine` | none | 1–2 min *(estimate)* |
| `ceph`, `array` | existing system | as its owner declares | as declared | 1–2 min *(estimate)* |
| AWS | EBS `gp3`; `zonal-ha`: [multi-AZ](https://docs.aws.amazon.com/ebs/latest/userguide/ebs-multi-az-volumes.html) | `machine`; `zone` | none while the standby is in sync | minutes; failover designed for 10 s |
| Google | Hyperdisk Balanced; High Availability variant | `machine`; `zone` | none | minutes |
| Azure | Premium SSD v2; Premium [ZRS](https://learn.microsoft.com/en-us/azure/virtual-machines/disks-redundancy) | `machine`; `zone` | none | minutes |

`shared` is an NFSv4.1 server that you run yourself (decided 2026-12-21), and EFS, Filestore or Azure Files in clouds. kermanich does not operate the server: the volume names it with `nfs: {server, path}`, and deleting the volume never touches it. The export needs `all_squash` with `anonuid` and `anongid`, because Linux cannot map user IDs on NFS and each copy has its own. Images that `chown` their folder at start therefore fail on such volumes, and the plan says so. NFS-Ganesha (LGPL-3.0) on a `replicated` volume stays an option for later.

Idle footprint: `dev` and `local` none; `replicated` as above; a shared volume about 100–200 MiB *(estimate)*.

**Cloud limits the plan must know**

| | AWS EBS | Google Hyperdisk | Azure |
|---|---|---|---|
| Changes | [4 in 24 h](https://aws.amazon.com/about-aws/whats-new/2026/01/amazon-ebs-up-to-four-volume-modifications), one at a time (6-hour wait until January 2026) | [once in 4 h](https://docs.cloud.google.com/compute/docs/disks/modify-hyperdisks), 6 h for some types | [type twice a day](https://learn.microsoft.com/en-us/azure/virtual-machines/disks-convert-types); speed [4 times in 24 h](https://learn.microsoft.com/en-us/azure/virtual-machines/disks-types) on Premium SSD v2 and Ultra; creating a v2 disk counts as one |
| Shrink | no | no | no |
| Disks per machine | [mostly 28, shared with network cards](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/volume_limits.html), or a separate limit on newer types | by machine type | [by size, for example 8 to 24](https://learn.microsoft.com/en-us/azure/virtual-machines/sizes/general-purpose/dsv6-series) |

## 6. How it works on our own nodes

**Layers:** local disk → LVM → DRBD (only `replicated`) → LUKS2 → filesystem. Encryption sits above DRBD, so replicas and the network see only ciphertext, and only the writing machine uses the key.

**DRBD rules,** each taken from its change log or guide:
- The copy always runs on a machine that holds a full replica. Many of the 2026 divergence fixes concern writers without a local disk.
- One network path, plain TCP. The multi-path transport had corruption bugs as well.
- Majority quorum. An isolated writer freezes and gives up its role when it meets newer data (`on-no-quorum suspend-io`, `on-suspended-primary-outdated force-secondary`). Freezing lets programs survive a switch restart.
- A weekly online comparison of both replicas.

### Fencing: one rule

**Nobody may write until the old writer is proven unable to. Time is never proof.**

Kubernetes detaches by force after 6 minutes if a node looks unhealthy ([`attach_detach_controller.go:91`](https://github.com/kubernetes/kubernetes/blob/1218fe6f204864a91b1ab0f6bf2bc542d9365518/pkg/controller/volume/attachdetach/attach_detach_controller.go#L91)). The other route is a taint that a person sets by hand, after checking that the machine is off.

| Storage | What stops the old writer |
|---|---|
| `replicated` | quorum: without a second machine, no write completes |
| `ceph` | the [blocklist](https://docs.ceph.com/en/latest/rbd/rbd-exclusive-locks/) on every storage daemon. It expires after an hour by default; we write five years, for exactly that client |
| `array` | NVMe or SCSI persistent reservation: evict the old key, abort its writes |
| AWS | force-stop the instance and wait for `stopped`, then detach. Multi-AZ: the failover call, which AWS never makes by itself |
| Google | [force-attach](https://docs.cloud.google.com/compute/docs/disks/repd-failover) blocks the old machine's writes (two-zone disks); otherwise stop it |
| Azure | deallocate the VM; `ForceDetach` (data disks only) as the last resort |
| `local` | nothing to fence, because the disk cannot move |

Where storage cannot prove it: cut the power through the machine's management controller (BMC) and read back "off". A dead power feed silences the BMC too, so the last resort is a person's signed `confirm-dead`, which lists the volumes at risk.

**No self-stopping lease.** A node that stops its programs when it cannot reach the control plane would break rule 10. Quorum does not: it asks storage peers, without which no replicated write is possible anyway.

**After a reboot** a node may restart its copies without the control plane, but only if the storage grants it the writer role: quorum with no other writer, a valid reservation, or a disk still attached.

**Cut off from the control plane but alive:** the storage peers still see the writer, so the copy stays where it is. Kubernetes cannot tell this apart from a dead machine.

### Placement

- The scheduler reserves CPU, memory, disk space and attachment slots in one commit. A copy never lands where its disk cannot follow.
- A new disk is created after the machine is chosen, so it is always in the right zone.
- A copy with a `local` volume can run on one machine only. The plan of a `drain` says so.
- **When a `local` disk is lost,** its volume becomes `unreachable`, and nothing is recreated. The owning engine (`Postgres`, `Stream`, `Bucket`) may declare that its other copies hold all the data. The deletion gate checks that claim, and only then is an empty volume made. The old disk is kept if the machine returns.

### Rebuild and free space

- A missing replica is rebuilt after 60 minutes, and never while more than a third of the machines are gone. Both numbers are LINSTOR's defaults.
- At most two rebuilds per machine at once.
- Space is not oversold. New volumes are refused when the pool could no longer rebuild after losing its largest machine.

### Snapshots, backup, encryption

- **Snapshots** freeze the filesystem, then snapshot all volumes of one copy together. That is crash-consistent. For application consistency the `Pod` offers a `quiesce` hook with a time limit. Databases use their own backup instead.
- **Backup** copies from a snapshot with kopia (Apache-2.0), encrypted, to a `Bucket` with object lock. The plan refuses a bucket that lives on the storage it protects.
- **Keys:** one per volume, wrapped by the class key. Machines that hold a replica keep the key sealed in their TPM, so they can take over or reboot while the control plane is down. Without a TPM they wait for `Secret`. Destroying a key is deleting the data.

### Shared files: allowed, not encouraged

| | Self-hosted, Filestore, Azure Files | EFS |
|---|---|---|
| Protocol | NFSv4.1 | NFSv4.1 |
| Locks | advisory | advisory, [512 per file](https://docs.aws.amazon.com/efs/latest/ug/features.html) |
| Size limit | yes | none, so the plan marks `size` as not enforced |

The plan warns when a `Service` mounts shared files, and suggests a `Bucket`. Base resources that are databases refuse them. Clients retry forever instead of returning errors, because errors can lose writes. The price is that a dead server hangs its clients. Longhorn [chose the opposite](https://longhorn.io/docs/1.13.1/nodes-and-volumes/volumes/rwx-volumes/) after hung nodes had to be rebooted; our agent instead moves the server and, if that fails, reports the node as stuck.

## 7. Operations

| Day | Operation | Effect | Data loss |
|---|---|---|---|
| 1 | `adopt` an existing disk | changes the spec | no |
| 2 | grow, change speed | changes the spec | no |
| 2 | `snapshot`, `backup`, `verify` | status only | no |
| 2 | `restore` | **new volume**, proposes a cutover | no, the old one stays |
| 2 | `move` to another machine or zone | new placement | no |
| 2 | `confirm-dead` (node) | status only | **can corrupt**: signature |
| 3 | delete; delete a snapshot or backup; destroy a key | – | **yes**: signature |
| 3 | `undelete` | within `keepAfterDelete` | no |

- **Removing the file** shows a delete in the plan. Without a signature nothing happens, and the volume is listed as "waiting for signature". With one, a last backup is taken and the disk is kept for `keepAfterDelete`. AWS does this with its [Recycle Bin](https://docs.aws.amazon.com/ebs/latest/userguide/recycle-bin.html). Elsewhere we keep the disk ourselves.
- Every route, including the API and agents, goes through the same gate.
- **Unused volumes** show since when, their size and their monthly price. They are reported, never removed.
- **Restore on AWS** loads data lazily, so the first reads are slow. We set AWS's paid fixed loading rate of up to [300 MiB/s](https://docs.aws.amazon.com/ebs/latest/userguide/initalize-volume.html), so the plan can say "full speed after about one hour per TiB".

## 8. Swapping the class

| From → to | How |
|---|---|
| faster or slower, same cloud type family | live |
| `local` → `replicated` | one restart, then a background copy. Protected only when that is finished |
| machine to machine, `replicated` | add a replica, wait, switch with one restart |
| machine to machine, `local` | one restart, then read through from the old machine while copying (`dm-clone`). Both machines are needed until it ends |
| one zone to multi-AZ, between clouds, own nodes to cloud, smaller size, `disk` → `shared` | planned migration: copy, catch up, stop, last copy, switch. The old volume stays |

## 9. When things fail

| Failure | What happens |
|---|---|
| Control plane down | reads, writes and failover protection go on; no growth, moves or new volumes |
| One replica lost | writes go on with the third vote; rebuild after 60 min |
| Writer isolated | it freezes; a new copy starts on the other replica |
| Both other machines lost | writes freeze. Going on with one replica takes a signature |
| Disk 80% full | grows if `maxSize` allows, otherwise an alarm |
| Pool nearly full | snapshots stop first; writes are protected longest |
| Cloud disk slow but not failed | alarm on write latency; engines with replicas may switch |
| Cloud change limit reached | the plan shows the next possible time |
| Volume gone from the cloud | stop and ask; never an empty replacement |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Operators saw pods ignore shutdown, forced detach, then "zombie LUNs and data corruption", found days or weeks later. They preferred an endless hang. Kubernetes added a switch, off by default | [PR 120344](https://github.com/kubernetes/kubernetes/pull/120344), [Red Hat bug 2022328](https://bugzilla.redhat.com/show_bug.cgi?id=2022328) | time is never proof; fencing is a table of real mechanisms |
| After a wrong traffic shift in 2011, EBS nodes all searched for new replica space at once and used it up. 13% of a zone's volumes hung, and 0.07% were never recovered | [AWS](https://aws.amazon.com/message/65648/) | wait, limit and stop rebuilds; reserve room for one machine |
| About 350 of 1,300 Ceph daemons at CERN crashed on one corrupt map. All block volumes stopped | [CERN, 2020](https://codimd.web.cern.ch/p/HJGnq3HVI) | prefer storage where each volume fails alone |
| Six flapping Ceph daemons became a multi-day outage. Two replicas with a minimum of one left data blocked | [GRNET, 2016](https://blog.noc.grnet.gr/tag/gdb.html) | two replicas only with a third vote; Ceph only with a team that knows it |
| Fly.io's local disks cost them the ability to drain machines. Getting it back was one of their biggest projects. Different LUKS header sizes broke moves | [Fly.io](https://fly.io/blog/machine-migrations/) | `move` exists from the start; the header size is fixed and recorded |
| Cloud disks are often slow rather than dead. AWS promises `gp3` 90% of its speed for 99% of the time | [PlanetScale](https://planetscale.com/blog/the-real-fail-rate-of-ebs) | "slow" is a failure state; databases default to their own replicas |
| `gp2` disks under 1 TiB reach full speed only on credits, which can run out after about 30 minutes | [AWS](https://docs.aws.amazon.com/ebs/latest/userguide/general-purpose.html) | no class uses burst types |
| EFS in bursting mode falls to 50 MiB/s per TiB, at least 1 MiB/s, without credits. GitLab reports that EFS and Azure Files perform poorly with many small files | [AWS](https://docs.aws.amazon.com/efs/latest/ug/performance.html), [GitLab](https://docs.gitlab.com/administration/nfs/) | elastic throughput by default; shared files get a warning |
| An agent deleted a production volume through an API without undo. The dashboard had 48 hours | [Railway, 2026](https://blog.railway.com/p/your-ai-wants-to-nuke-your-database) | same gate and same undo on every route |
| A name collision deleted a whole environment. Volumes set to "retain" saved most of the data; ZooKeeper's were deleted and came back from backup | [InfluxData](https://www.influxdata.com/blog/deleting-production-steps-how-fix-it/) | workloads never delete volumes; backup is on by default |
| Pods got stuck because network cards had taken the disk slots | [KEP-4876](https://github.com/kubernetes/enhancements/tree/c8f520d6740301c38bc10bd590eebdaded25a627/keps/sig-storage/4876-mutable-csinode-allocatable) | slots are counted live, network cards included |
| Changing file owners at every mount made starts time out | [KEP-695](https://github.com/kubernetes/enhancements/tree/c8f520d6740301c38bc10bd590eebdaded25a627/keps/sig-storage/695-skip-permission-change) | owners are mapped at mount time, never rewritten |

I found no independent post-mortem of DRBD 9. Its record rests on the vendor, its change log, and [one operator](https://palark.com/blog/kubernetes-storage-performance-linstor-ceph-mayastor-vitastor/) who trusts both LINSTOR and Ceph. No public post-mortem of `gp2` credit exhaustion turned up either.

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| kubernetes `1218fe6f2048`, `attachdetach/reconciler/reconciler.go:205-300` | detach before attach; one operation per volume | no timeout path |
| enhancements `c8f520d67403`: KEP-2268 | a person can declare a machine dead | signed, expires, lists the volumes |
| KEP-1790 | a failed growth can be retried smaller | same |
| KEP-3751 | speed changes are separate from creation | a field, not another class object |
| KEP-5541 | "unused since" | plus price |
| KEP-962, untouched since 2019 | freeze hooks belong to the program | a field in `Pod`, with a limit |
| KEP-1472 | free space must reach the scheduler | reserved in the same commit, not published and possibly old |
| aws-api-models `fb6d69ae26df`, `ec2-2016-11-15.json` | change limits, `Force` warnings, attachment limits read at run time | – |
| DRBD `b85d6fd44448`, ChangeLog; LINSTOR guide, auto-evict | rules in section 6 | our core is the only control plane |
| Linux [`5a47c2080a73`](https://github.com/torvalds/linux/commit/5a47c2080a7316f184107464e4f76737c0c05186) | NVMe reservations, also in the kernel's own target | only for real arrays: that target still had preemption bugs fixed in October 2026 |

## 12. Hardest problems and cost

1. **Trust in DRBD 9.** The fault test needs real machines, switches and disks, and has to be repeated for every version we pin.
2. **The kernel module.** Until Linux 7.5 we build and sign it per kernel. Secure Boot needs the customer's key. GPL-2.0 applies to the module, which ships as its own package.
3. **Fencing across six kinds of storage.** Each needs tests with a writer that is alive and cut off.
4. **Space for snapshots.** A thin pool that fills up breaks every volume in it, so the reserve has to be strict. It costs roughly 20% of the disk *(estimate)*.
5. **Disk cost:** `replicated` stores everything twice. A self-replicating engine on it would store six copies, so the plan refuses that pairing unless forced.

## 13. Needs from others

- **`Pod`:** a `quiesce` hook with a time limit, and user ID mapping at mount.
- **`StatefulService`:** a volume template whose size can grow. It keeps volumes when scaling down, and starts a copy only after the writer number was granted.
- **`Postgres`, `Stream`, `Bucket`:** a checkable statement that other copies hold all data of a lost local volume.
- **`Bucket`:** object lock, and a way to tell which storage it sits on.
- **`Secret`:** wrapping keys, and keys sealed on the node.
- **`Telemetry`:** write latency and fill level. A missing value raises an alarm.
- **Core and nodes:** disk space and slots as countable things, BMC access, node states "cut off" and "confirmed dead", prices per class, and kernel module delivery.

## 14. Open questions

1. **DRBD or Ceph as the default?** *Decided: Ceph.* The earlier recommendation was: DRBD behind the gate, Ceph by connection. If most users will have ten or more storage machines, Ceph deserves another look, because it would also serve `Bucket`.
2. **Require Linux 7.5 for `replicated`?** Recommended: no. Ship the module for 6.12 and later, and drop it once the long-term distributions ship 7.5.
3. **`restoreWindow` does not fit.** The README means "any moment", but volumes restore only to snapshots. Recommended: add a promise `restorePoints` (interval and age).
4. **Add `reboot` to `survives`?** A `local` disk survives a reboot but not the loss of the machine, and `process` undersells that. Recommended: yes, between `process` and `machine`. A cloud machine's own disks would still be marked as lost on stop and start.
5. **Should `shared` be in the first release?** Decided 2026-12-21: yes, on an NFS server that you run, and on the clouds' file services. A server operated by kermanich follows once `replicated` has passed its gate.
