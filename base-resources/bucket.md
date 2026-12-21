# Bucket

Objects over HTTP with the S3 API. Checked on 2026-12-19. Nothing here was tested. Estimates are marked *(estimate)*.

## 1. What it is

A named place for objects. Programs use it with any S3 library. It holds everyone else's backups, so it starts early and depends on little.

**It is not**
- **a disk or a shared folder.** S3 has no partial overwrite, no locks and no general rename. Amazon's own file client [refuses what S3 cannot do](https://github.com/awslabs/mountpoint-s3/blob/db1e4a00d24cffb7b0a355fe948a3cc90b0d9d06/doc/SEMANTICS.md) rather than emulate it. Use `Volume`.
- a web host, an event source or a query engine.
- the storage cluster. That is a concrete type, `CephCluster`, in a platform namespace. Many buckets share one.

## 2. Contract

S3 over HTTP, Signature Version 4. "S3 compatible" means something different in every product, so the contract is a list with a test suite.

| Tier | What |
|---|---|
| **Core**, every production class | put, get with ranges, head, delete, bulk delete, copy; multipart (5 MiB minimum part, 10,000 parts, 5 TiB object); `ListObjectsV2` in byte order of the key; **reads and lists see every finished write**; presigned GET and PUT; user metadata; checksums CRC64NVME, CRC32C, SHA-256 |
| **Core: conditional writes** | `If-None-Match: *` and `If-Match` on put and on completing a multipart upload. Exactly one of several concurrent writers wins, the others get 412 or 409 |
| **Extended**, the plan fails if the class lacks it | versions, object lock, expiry by prefix and age, `UploadPartCopy`, tags |
| **Refused** | ACLs, bucket policies, SSE-C (encryption with the caller's key), S3 Select, website settings, creating or configuring buckets through S3: settings have one writer, the `Bucket` object |

- **ETags are opaque.** They may change when the class is swapped, so compare checksums.

**What the engines really support**

| | AWS S3 | Google, XML API | Cloudflare R2 | Azure Blob |
|---|---|---|---|---|
| S3 API | yes | [partly](https://docs.cloud.google.com/storage/docs/migrating) | [partly](https://developers.cloudflare.com/r2/api/s3/api/) | none found |
| Conditional writes | [yes](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html) | **own header only, and [400 on multipart](https://docs.cloud.google.com/storage/docs/request-preconditions)** | yes, atomic | [yes, in its own protocol](https://learn.microsoft.com/en-us/rest/api/storageservices/specifying-conditional-headers-for-blob-service-operations) |
| Versions | yes | as "generations" | **no** | not through S3 |
| Object lock | yes | [own version of it](https://docs.cloud.google.com/storage/docs/object-lock) | **no**, but [own lock rules](https://developers.cloudflare.com/r2/buckets/bucket-locks/) by prefix and age | not through S3 |
| `UploadPartCopy` | yes | no | not checked | – |

So `If-None-Match` does not protect a program that talks to Google directly. That is one reason for the proxy in section 6.

## 3. Example

```yaml
kind: Bucket
name: media
```

```yaml
# in the Service
uses:
  - {ref: Bucket/media, as: MEDIA, access: write}   # gives MEDIA_BUCKET, AWS_ENDPOINT_URL_S3, rotating keys
```

A backup bucket, and its second copy in another installation:

```yaml
kind: Bucket
name: pg-backup
spec:
  requires: {survives: machine}
  lock: {atLeast: 14d}
  quota: {bytes: 4TiB}
  access:
    - {to: /shop/Postgres/orders, role: append}      # other namespace
---
kind: Bucket                           # lives elsewhere, with its own credentials
name: pg-backup-copy
spec:
  copyFrom: {ref: site-a/Bucket/pg-backup, every: 15m}
  lock: {atLeast: 30d}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `access[]` | `to`, `role`, optional `prefix` | `uses` from the same namespace is enough, others get nothing (as in `Identity`) | in place, seconds |
| `versions.keep` | how long deleted and overwritten objects stay | 7 days; `dev` 1 day | in place. Shorter **loses data** |
| `lock.atLeast`, `lock.mode` | new objects cannot be deleted before this age | off; `governance` | in place, for new objects. Needs `versions`, except on R2 |
| `expire[]` | `prefix`, `after`. An empty prefix needs `all: true` | none | in place. New or shorter **loses data** |
| `abortUploadsAfter` | removes unfinished multipart uploads | 7 days | in place |
| `quota` | `bytes`, `objects` | from the namespace budget | in place. Full means writes fail |
| `expectObjects` | size hint. Splits the index early, because [large ones are slow and splitting blocks writes briefly](https://docs.ceph.com/en/latest/radosgw/dynamicresharding/) | 1 million | in place |
| `public[]` | prefixes anyone may read through a `Route` | none, and a guardrail forbids it | in place |
| `copyFrom` | this bucket pulls new objects from another, never deletions | none | in place |

**Roles:** `read`, `write` (includes delete), `append` (new keys only; repeating an identical upload succeeds), `prune` (delete objects whose lock has ended).

- `versions` is on by default because it is the only undo. Google switches on [7 days of soft delete](https://docs.cloud.google.com/storage/docs/soft-delete) for the same reason. The cost is paying for deleted data. Use `0` for scratch data.
- `compliance` mode cannot be undone by anyone. On own hardware the plan warns: if undeletable data fills the cluster, only more disks help.

## 5. Classes

### The self-hosted engine

| Engine | Licence, people *(a)* | Redundancy | Contract | On record | Verdict |
|---|---|---|---|---|---|
| **Ceph RGW** | LGPL-2.1/3. [Maintained lines](https://docs.ceph.com/en/latest/releases/) 20.2.5 and 21.2.1. Busiest author 17% | copies or erasure coding | all of it | a [data-loss bug in early 19.2](https://github.com/ceph/ceph/blob/a4398443a6dcfc4ec3fe1df2e09a4394383af824/doc/releases/squid.rst), fixed in 19.2.2 | **production** |
| **RustFS** | Apache-2.0, Rust. 1.0 on 2026-09-16, [1.1.0](https://github.com/rustfs/rustfs/releases/tag/1.1.0) on 2026-12-18. Busiest author 42% | erasure coding | nearly all | since 1.0: [history lost after power failure](https://github.com/rustfs/rustfs/issues/8236) with default settings, [wrong bytes with status 200](https://github.com/rustfs/rustfs/issues/9820), [objects unreadable after a 10 s outage](https://github.com/rustfs/rustfs/issues/9876) during a drain. All closed within days or weeks | **preview** |
| SeaweedFS | Apache-2.0, releases weekly. Two people wrote 60% | copies, erasure coding later in the background | nearly all | [two conditional writers can both win](https://github.com/seaweedfs/seaweedfs/issues/12842); [delayed loss after cleanup](https://github.com/seaweedfs/seaweedfs/issues/11366); until October, [deleting a full bucket just worked](https://github.com/seaweedfs/seaweedfs/issues/11660) | no |
| Garage | AGPL-3.0, Rust, 2.6.0. Busiest author 30% | 3 copies only; erasure coding is a [stated non-goal](https://github.com/deuxfleurs-org/garage/blob/d54dc3859cab26f674d5d4f4f978a51124a462b4/doc/book/design/goals.md) | [no versions, no lock](https://github.com/deuxfleurs-org/garage/blob/d54dc3859cab26f674d5d4f4f978a51124a462b4/doc/book/reference-manual/s3-compatibility.md), no conditional put in `src/api/s3/put.rs` | its index files [tend to break after power loss](https://github.com/deuxfleurs-org/garage/blob/d54dc3859cab26f674d5d4f4f978a51124a462b4/doc/book/cookbook/real-world.md), so it advises snapshots | no: fails the contract, not the licence |
| [Silo](https://github.com/pgsty/silo), a fork of the [archived MinIO](https://github.com/minio/minio) | AGPL-3.0. One person wrote 97 of the last 100 commits | erasure coding | nearly all | not searched | no: one person |
| Apache Ozone | Apache-2.0, many authors | copies or erasure coding | conditional put [only since 2.2](https://ozone.apache.org/blog/2026/07/08/ozone-s3-conditional-request), July 2026 | not searched | no: versions and object lock not confirmed |

*(a) Share of the latest non-merge commits, up to 500, on 2026-12-19.*

> **Decided since (2026-12-21): no Ceph for now**, because of its memory. Production buckets are S3 on AWS. On own hardware there is no production `Bucket` yet. What follows is the earlier decision and its reasons.

**Decision: Ceph RGW for production, Versity Gateway for `dev`, RustFS as a preview behind the same interface.** Ceph is the only candidate with the whole contract, several companies behind it and years of use by others. **It costs** 14 to 22 GiB of memory per machine and a large controller. `Volume` decided not to run Ceph; this would be the one place where we do.

**What would change my mind**
- *To RustFS:* twelve months without a bug that loses acknowledged writes, and our fault suite passed (power cuts, swapped disks, lost nodes during a drain). It would then fit better: Rust, Apache-2.0, one process, [308 MiB peak in its own test](https://github.com/rustfs/rustfs/releases/tag/1.1.0).
- *Away from Ceph:* our controller cannot replace a disk and upgrade a cluster unattended in a real lab.

**Is Garage's AGPL a problem?** No. Run unmodified as a separate program, it is an "aggregate" (section 5 of the licence), and the network clause (section 13) applies only to modified versions. We would offer its source with our builds and publish any patch. A lawyer should confirm this before we ship any AGPL engine.

### Promises

| Class | Implementation | `survives` | Data lost after that | Downtime | `restoreWindow` |
|---|---|---|---|---|---|
| `dev` | [Versity Gateway](https://github.com/versity/versitygw) 1.12 (Apache-2.0) on a directory | `process` | all, if the disk dies | restart | 1 day |
| self-hosted production | Ceph 20.2 | `machine`; `zone` with 3 zones | none | under 1 min for part of the keys *(estimate; a silent disk is declared dead after 20 s)* | `versions.keep` |
| AWS | S3 Standard | `zone` | none | none expected | `versions.keep` |
| Google | Cloud Storage | `zone`; `region` with a [dual-region bucket](https://docs.cloud.google.com/storage/docs/locations) | none; across regions up to 15 min with turbo replication, otherwise no stated limit | none expected | `versions.keep` |
| Cloudflare | R2 | `zone` ([several data centres in one region](https://developers.cloudflare.com/r2/reference/durability/)) | none | none expected | **0**: no versions |
| Azure | **none in the first release** | | | | |

- `region` elsewhere needs a second bucket with `copyFrom`. Its interval is then `maxDataLoss`. R2 suits this: egress is free, and `lock` becomes an R2 lock rule. That is weaker, because a token that may edit the bucket can remove it.
- **Azure:** Blob has no S3 API. The existing gateway checks conditions [first and writes later](https://github.com/versity/versitygw/blob/dc39607ff57e6fba599a2d1e786e84976324ab59/backend/azure/azure.go#L3239-L3258), so two writers can both win, and it keeps object locks in metadata that Azure does not enforce. Until our proxy speaks Blob: the concrete Azure type, a bucket on R2 or S3, or Ceph on virtual machines.

**Footprint**

| | Idle |
|---|---|
| `dev` | one process, about 60 MiB *(estimate)* |
| self-hosted, smallest (3 machines, 2 disks each) | Ceph's documentation asks for [4 GiB per disk and 5 GB per monitor](https://github.com/ceph/ceph/blob/a4398443a6dcfc4ec3fe1df2e09a4394383af824/doc/start/minimum-hardware.rst). With manager and gateway that is about 14 GiB per machine, the bare minimum. Ceph also advises [twice the memory target per disk](https://docs.ceph.com/en/latest/start/hardware-cpu-memory/) as headroom, so plan for about 22 GiB. 1 core idle *(estimates)* |
| self-hosted, recommended | 4 machines with SSDs for the index. The fourth lets the cluster repair itself before anyone buys a part |
| proxy, per node using buckets | 30 MiB *(estimate)* |

**Copies or erasure coding:** three copies up to 6 machines (33% usable). From 7 machines, new objects use 4+2 erasure coding (67% usable), because Ceph recommends [one machine more than the parts](https://github.com/ceph/ceph/blob/a4398443a6dcfc4ec3fe1df2e09a4394383af824/doc/rados/operations/erasure-code.rst). A profile can never be changed, so the controller creates a new pool and moves objects in the background.

## 6. How it works on our own nodes

### The proxy
S3 signatures [cover the host name](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_sigv-create-signed-request.html). A DNS alias in front of AWS or Ceph therefore does not work, and rule 5 (the address is ours) needs a process that checks our signature and signs again. It is a small stateless Rust program on each node that runs a user of a bucket, and behind `Route` for outside traffic.

| It does | Because |
|---|---|
| check identity, verb and prefix | one grammar for all engines. RustFS published 44 security advisories in twelve months and SeaweedFS 58, many about policies, ACLs and side doors that we do not offer |
| refuse everything outside the contract | a program cannot start to depend on one vendor |
| absorb new SDK behaviour, check checksums | see section 10 |
| translate for Google | `If-None-Match: *` becomes "generation must be 0". Conditional multipart goes to a temporary key, then a conditional copy |
| note changed keys during a migration | section 8 |

**Costs:** we own a program in the data path, roughly one core per 5–10 Gbit/s *(estimate)*. For heavy analytics, `provider: {aws.s3: {direct: true}}` hands out the real endpoint. A swap then restarts every user, and the plan says so.

### Credentials
- SDKs fetch short-lived keys from the node through the [container credential provider](https://docs.aws.amazon.com/sdkref/latest/guide/feature-container-credentials.html), without a restart. Old tools get a key file, and a rotation is then a rollout.
- The proxy holds no master key. It exchanges the workload's own `Identity` token for an engine credential with the same limits: AWS STS, Google federation, or [Ceph's STS](https://docs.ceph.com/en/latest/radosgw/STS/). A hole in the proxy alone does not open other buckets.
- **Presigned links** are checked by the proxy. On AWS a link dies [with the temporary key that signed it](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html). Ours stays valid for its own time, 12 hours by default and 7 days at most, as long as the grant exists.
- **Public:** the engine's bucket is never public. `public` opens a prefix on the proxy behind a `Route`. A guardrail forbids it by default, and the plan shows how many objects and bytes become readable.

### Ceph, run by our controller
- Monitors are a `StatefulService` of three. Each disk is a raw `Volume` of class `local` with its own storage daemon. Gateways are a `Service`. No cephadm, no Rook.
- The controller removes or restarts something only when Ceph confirms it (`ok-to-stop`, `safe-to-destroy`).
- **Versions:** we ship the previous major, 20.2 today, and never a major before its third point release.
- **Silent corruption:** every block has a checksum. Ceph re-reads everything every 7 days by default, and we repair from the other copies. Overdue checks raise an alarm.
- **Room to repair:** with *n* machines the plan warns at 85% × (n−1)/n, so 64% for four. Ceph [blocks writes at 95%](https://docs.ceph.com/en/latest/rados/troubleshooting/troubleshooting-osd/). Quotas make `Telemetry` hit its limit before `Postgres` backups do.

### Start order and what may depend on it
1. Core, nodes, local disks, `Secret`.
2. Ceph, from images in the installation bundle.
3. Proxy and system buckets: core backups, images, database backups, stream segments, logs.
4. `Registry`, `Postgres`, `Stream`, `Telemetry`.

`Bucket` must never need `Registry`, `Postgres`, `Stream`, or a public certificate. Installations may exchange state here with conditional writes, but only in a bucket outside the installations it coordinates.

## 7. Operations

| Day | Operation | Effect | Data loss |
|---|---|---|---|
| 1 | create, grant | spec | no |
| 1 | `adopt` an existing cloud bucket | creates the object, changes nothing, lists public access and open uploads | no |
| 2 | `undelete --prefix --at <time>` | acts: puts the versions of that moment back on top | no |
| 2 | `inventory` | acts: list of keys, sizes, checksums, cost per prefix | no |
| 2 | `verify --sample 1%` | acts: reads objects and compares checksums | no |
| 2 | `who-read`, `why-denied` | reads | no |
| 2 | shorten `versions` or add `expire` | spec; the plan counts what goes, from a listing or the last inventory with its date | **yes: signature** |
| 2 | cluster: `add-machine`, `add-disk` | spec; data spreads in the background with a speed limit | no |
| 2 | cluster: `replace-disk`, `drain-machine` | expiring claim; one machine at a time, refused below the minimum | no |
| 2 | cluster: upgrade | workflow: one monitor, one machine, wait, rest | no |
| 3 | `migrate --class` | new resource plus cutover | no |
| 3 | restore a lost bucket from its copy | new resource plus cutover | back to the last copy |
| 3 | `retire`, then `purge` | below | purge: **yes** |

**Deletion**
- Removing the file only detaches the bucket. It keeps working and is listed as unowned, with its cost.
- `purge` needs a signature. The bucket first refuses all requests for 7 days and can be brought back with one command. Then objects are deleted in batches that can be stopped. Locked objects stop it.
- There is no "delete even if not empty" flag. Terraform has one, `force_destroy`, and it [also skips governance locks](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/internal/service/s3/bucket.go#L1723-L1736).
- Physical names are fresh and never reused. On AWS they live in the [account's own namespace](https://docs.aws.amazon.com/AmazonS3/latest/userguide/gpbucketnamespaces.html), where no other account can take them.

**Against an attacker**

| Who was taken over | Can | Cannot |
|---|---|---|
| a workload with `write` | hide or overwrite current objects, and read them | remove old versions, change expiry or locks, encrypt with its own key |
| a database writing backups (`append`) | add objects, fill its quota | touch existing ones |
| an engine administrator, or root on storage machines | destroy everything on that cluster, locks included | reach the second copy, because the **copy pulls** with read-only rights and its own locks |

## 8. Swapping the class

A planned migration. The old engine decides all conditional writes until the switch, the new one afterwards, never both.

1. Create the target. List the source, copy everything, keep part sizes so most ETags survive.
2. The proxies note each changed key before forwarding a write. A copier follows. The notes only save time: if a node dies with them, the source is listed again.
3. Compare: key, size and checksum of every object. Where the source has no full checksum, both sides are read completely.
4. Pause writes, 10–60 s *(estimate)*. Clients get 503 and retry. Last keys copied, then switch. Same address, same credentials, no restart.
5. Copy backwards for 7 days, so going back stays possible. The old bucket is retired, not deleted.

**What changes for programs:** version IDs, modification times, and some ETags. A loop using `If-Match` gets one 412 and reads again. Old versions stay in the retired bucket and are not moved. **Backup buckets are not migrated at all:** the writer starts a new full backup in the new bucket, and the old one ages out.

**Why not read from both and fill the new one on demand?** Cloudflare's Sippy does that. A deleted object [comes back from the source](https://developers.cloudflare.com/r2/data-migration/sippy/), and `If-None-Match` would need two engines to agree.

**How long** *(all calculated, then roughly doubled for comparing and trouble)*

| Objects, data | Small own cluster, 2,000 objects/s, 5 Gbit/s | Between clouds, 10,000 objects/s, 20 Gbit/s | Write requests at R2's [$4.50 per million](https://developers.cloudflare.com/r2/pricing/), one per object |
|---|---|---|---|
| 1 million, 1 TB | 1 hour | 15 min | $5 |
| 100 million, 50 TB | 2 days | 12 hours | $450 |
| 2 billion, 500 TB | 3–4 weeks | 5–7 days | $9,000 |

Leaving a cloud adds its egress charge. The plan shows the total first.

## 9. When things fail

| Failure | What happens |
|---|---|
| Proxy crashes | restarts in under a second *(estimate)*; SDKs retry |
| Disk or machine lost | reads and writes continue after a short stall; copies are rebuilt elsewhere if there is room |
| Two of three monitors lost | the cluster stops. Nothing is lost |
| Control plane or Git down | no effect. Proxies keep grants on disk, nodes renew credentials themselves |
| Cluster nearly full | early alarm, then quotas, then writes stop. Freeing space from there needs an operator |
| **Whole bucket down** | users must survive 24 hours: `Postgres` keeps its log on disk, `Stream` keeps segments, nodes run images they have, `Telemetry` buffers and then drops, the audit export waits |
| Whole cluster lost | only buckets with a copy elsewhere survive. Without one, the plan says: "backups and data are in the same place" |
| A bucket vanished from the cloud | stop and ask; never create an empty one under the same name |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| One mistyped input removed too many S3 servers. Index and placement needed full restarts, over 4 hours | [AWS, 2017](https://aws.amazon.com/message/41926/) | one machine at a time, a minimum that commands cannot cross, and no console or plan that needs a bucket |
| An abuse report about one URL switched off the whole R2 gateway for 59 minutes | [Cloudflare, February 2025](https://blog.cloudflare.com/cloudflare-incident-on-february-6-2025/) | no "disable" above a single bucket; system buckets are exempt from bulk actions |
| New keys went to the wrong environment, the old ones were deleted. All R2 writes failed for 67 minutes | [Cloudflare, March 2025](https://blog.cloudflare.com/cloudflare-incident-march-21-2025/) | an engine credential is removed only after its successor was seen in use at every proxy |
| Stolen keys re-encrypted victims' objects through SSE-C. Since April 2026 AWS [blocks SSE-C on new buckets](https://docs.aws.amazon.com/AmazonS3/latest/userguide/default-s3-c-encryption-setting-faq.html) | [The Register, 2025](https://www.theregister.com/2025/01/13/ransomware_crew_abuses_compromised_aws/) (search excerpt only) | SSE-C is not in the contract; workloads never get rights over versions |
| Attackers set an expiry rule and let the cloud delete. A policy that denies deletes [does not stop expiry](https://docs.aws.amazon.com/AmazonS3/latest/userguide/troubleshoot-lifecycle.html) | [MITRE T1485.001](https://attack.mitre.org/techniques/T1485/001/) | `expire` counts as data loss, needs a signature, and an empty prefix is refused |
| In January 2025 AWS SDKs began sending new checksums by default. CloudNativePG's backup plugin still documents [switching them off](https://github.com/cloudnative-pg/plugin-barman-cloud/blob/593b06274175c2b4ba383e4409c1622a9c9bb5ab/web/docs/object_stores.md) for some stores | [AWS SDK notice](https://github.com/aws/aws-sdk-go-v2/discussions/2960) | the proxy ends the SDK's framing; a nightly test with the newest SDKs against every class |
| Strangers' requests to a private bucket were billed to its owner, until AWS changed that in 2024 | [AWS](https://aws.amazon.com/about-aws/whats-new/2024/08/amazon-s3-no-charges-several-http-error-codes) | physical names cannot be guessed and never appear outside; cost per bucket is shown |
| Copying an object onto itself marked its data for deletion, in early Ceph 19.2 | [Ceph 19.2.2 notes](https://github.com/ceph/ceph/blob/a4398443a6dcfc4ec3fe1df2e09a4394383af824/doc/releases/squid.rst) | stay one major behind; `verify` runs after each upgrade step |
| 350 of 1,300 Ceph daemons stopped at once because of a compression library | [CERN, 2020](https://twiki.cern.ch/twiki/bin/view/LCG/CERNProdIncident200220) | copies inside one cluster share its bugs, so system buckets want a second copy on another engine |
| Rook at home: a 2+1 profile, daemons out of memory, two of them wiped by hand. Objects were gone for good. Changing the profile afterwards crashed every storage daemon | [LittleFox, 2021](https://lf-net.org/blog/posts/2021-09-20_post-mortem-ceph/) | never one spare part; memory is reserved; wiping a disk Ceph calls unsafe needs a signature; a new profile means a new pool |
| One empty field gave a customer's cloud a hidden one-year life, and it was deleted. Backups in object storage helped bring it back | [Google, 2024](https://cloud.google.com/blog/products/infrastructure/details-of-google-cloud-gcve-incident) | empty never means a default that deletes; backups belong to a different owner than the data |
| Kubernetes' bucket interface began in 2019 and targets beta in 2026. The data protocol is an explicit non-goal, so moving is left to the application | [KEP-1979](https://github.com/kubernetes/enhancements/tree/c8f520d6740301c38bc10bd590eebdaded25a627/keps/sig-storage/1979-object-storage-support) | we fix the protocol, not only the creation |

I found no good public post-mortem of a company's Rook cluster, and no first-hand one of a wrong expiry rule.

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| enhancements `c8f520d67403`, `keps/sig-storage/1979-object-storage-support` | a bucket and the right to use it are separate things | the grant lives on the bucket; credentials rotate and are never copied into a secret |
| rook `ac55ba1817e6`, `ceph-cluster-crd.md`, `ceph-object-store-crd.md` | disks are wiped only after `yes-really-destroy-data`; an object store with buckets refuses deletion | a signature for exactly these resources, not a text that can be left in a file |
| ceph `a4398443a6dc`, `rgw_rest_s3.cc:3036-3037,4968-4969`, `doc/radosgw/`, `doc/rados/operations/`, `cephadm/upgrade.rst` | conditional writes, upgrade order, safety questions | our controller, no SSH, no second orchestrator |
| ceph `src/test/rgw/s3-tests` (MIT) | the base of our contract tests | plus concurrent conditional writes, power loss, newest SDKs |
| versitygw `dc39607ff57e`, `posix.go:5616-5660`, `azure.go:3239` | conditions checked again under a lock at publication | not used for Azure |
| terraform-provider-aws `2e4ba701d503`, `s3/bucket.go:1723-1736` | – | no forced emptying |
| garage `d54dc3859cab`, rustfs `01e189f7e46f`, seaweedfs `efb7421a611b` | documentation, issues, advisories | section 5 |

## 12. Hardest problems and cost

1. **Operating Ceph without people who know Ceph.** The largest risk here. It costs a controller, a lab with real disks to break, and repeating those tests for every Ceph release.
2. **The proxy must be exactly right.** Signatures, streaming, ranges and odd keys need permanent fuzzing. A mistake there is a data leak in every class at once.
3. **Conditional writes on Google** are built from our own steps and need a concurrency proof.
4. **Moving billions of objects** can be made safe and visible, not fast.

## 13. Needs from others

- **`Identity`:** tokens issued on the node while the control plane is down, accepted by AWS, Google and Ceph; one identity per workload, not per node.
- **`Volume`:** raw `local` disks with stable IDs; no removal unless Ceph confirms. In return, every bucket publishes what it depends on: storage, machines, site, account and keys. `Postgres` and `Volume` ask for this.
- **`Postgres`, `Stream`, `Registry`, `Telemetry`:** survive 24 hours without the bucket; separate identities for `append` and `prune`; start a new backup chain instead of migrating one.
- **`Route`:** streaming without buffering, no size limit, 503 passed through unchanged.
- **`Secret`:** Ceph's keys, also in the recovery kit.
- **Nodes:** an installation bundle with Ceph's images, because `Registry` comes later.
- **Core:** the deletion gate must see expiry and retention changes, not only deletes. A check that a backup does not share its storage, site or account with its source.
- **README:** the keys `host`, `port`, `username`, `password` do not fit S3. We need `endpoint`, `bucket`, `region` and a credential address. "Who owns what" names no owner for storage clusters.

## 14. Open questions

1. **Is Ceph's size acceptable as the only production engine?** Recommended: yes for now, with RustFS as a visible preview and the gate in section 5. Three small machines then have no production `Bucket` and should use one elsewhere.
2. **Our own proxy in the data path, also in clouds?** Recommended: yes, with `direct` as the way out. Without it, rule 5 cannot hold for S3, and Google fails the contract.
3. **Must system buckets have a second copy?** Recommended: an installation is not marked `production` until they do, or someone signs that they accept the risk.
4. **Azure without a production class at first?** Recommended: yes. Teach the proxy the Blob protocol after Google works.
5. **One Ceph for `Bucket` and `Volume`?** `Volume` chose DRBD. Recommended: keep it that way. Backups then sit on different storage than the disks they protect.
