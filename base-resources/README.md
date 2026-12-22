# Base resources: shared contract

A base resource works on our own nodes and in clouds, and is defined by a protocol that programs already speak. The reasons are in [`../IDEA.md`](../IDEA.md), section 11. This file fixes what all designs share.

**Status, 2026-12-19:** all 19 designs are written from documentation, source code and incident reports. **Since then a part has been built.** The `spec<n>.md` files in each repository say what, and how it was tested. The rest of this page is from before that. Other footprints are estimates. This contract was then corrected where several designs found the same mistake. [Decisions for the owner](#decisions-for-the-owner) are at the end.

## The list

| Resource | What it is | Contract | Closest Kubernetes thing |
|---|---|---|---|
| [`Pod`](pod.md) | containers that start, live and stop together on one node. Never created directly: it is a template inside the four workload types | OCI image and runtime | Pod |
| [`Service`](service.md) | interchangeable copies behind one stable address, with rollouts and scaling | OCI image, TCP/UDP/HTTP | Deployment + Service + HPA + PodDisruptionBudget |
| [`StatefulService`](stateful-service.md) | copies with a lasting identity and their own volumes | same | StatefulSet |
| [`NodeService`](node-service.md) | one copy on every matching node | same | DaemonSet |
| [`Job`](job.md) | work that runs to an end, once or on a schedule | OCI image, exit code | Job + CronJob |
| [`Route`](route.md) | traffic from outside to a `Service` | HTTP, TLS, TCP | Ingress, Gateway API |
| [`Domain`](domain.md) | DNS names and their certificates | DNS, ACME | external-dns + cert-manager |
| [`NetworkPolicy`](network-policy.md) | who may talk to whom | IP, identity | NetworkPolicy |
| [`Volume`](volume.md) | a disk or shared files that outlive a copy | block device, POSIX files, NFS | PersistentVolumeClaim + StorageClass + snapshots |
| [`Config`](config.md) | settings as files or variables | files, environment | ConfigMap |
| [`Secret`](secret.md) | values nobody should read in Git, a plan or a log | files, environment | Secret + external-secrets |
| [`Identity`](identity.md) | who a workload is, to other workloads and to clouds | OIDC, X.509 | ServiceAccount |
| [`Postgres`](postgres.md) | a Postgres database | Postgres protocol | CloudNativePG |
| [`Cache`](cache.md) | a fast store that may lose its content | Redis protocol | – |
| [`Bucket`](bucket.md) | objects over HTTP | S3 API | COSI |
| [`Stream`](stream.md) | an ordered, replayable log of records | Kafka protocol | Strimzi |
| [`Queue`](queue.md) | work items handed to one worker each | AMQP 1.0 (proposed) | – |
| [`Telemetry`](telemetry.md) | where logs, metrics and traces go, and what rollout checks read | OTLP | – |
| [`Registry`](registry.md) | where images are stored and served. One per installation, made by the installer | OCI distribution | – |

**Supporting kinds** that the designs added, owned by the platform team: `Entry` (the shared front door behind `Route`: addresses, edge nodes, announcement), `KafkaCluster` (what a `Stream` runs on), `HostAccessGrant` (who may reach into a node), `Alert` (a health question that keeps running).

**Naming trap:** our `Service` is the running program *and* its address. In Kubernetes those are two objects, Deployment and Service.

## Shape of every object

```yaml
kind: Postgres
name: orders
spec:
  class: standard                 # optional; otherwise the namespace's default
  requires: {survives: machine}   # optional; the plan fails if the class cannot promise it
  version: "18"                   # fields of this type
  provider:                       # optional, typed; makes the object non-portable
    aws.aurora: {…}
```

- Names are unique per kind in a namespace. Objects in the same namespace refer to each other as `Kind/name`. A reference to another namespace needs a grant there.
- **Using something:** workloads list what they need in `uses`, which sits beside `pod`, and kermanich delivers the connection. Keys follow the Service Binding specification (`host`, `port`, `uri`, `username`, `password`, `certificates`). A type adds its own where those do not fit: `endpoint`, `bucket` and `region` for `Bucket`, `address` for `Queue`.

```yaml
uses:
  - {ref: Postgres/orders, as: DB}                      # variables DB_HOST, DB_PORT, …
  - {ref: Bucket/media, as: MEDIA, access: write}       # more than the type's normal role
  - {ref: Config/switches, at: /etc/shop/live}          # files instead of variables
```

- **Permission has one name everywhere: `access`.** In `uses` it names the role a workload wants. On the resource it lists who may have which role, with an optional `prefix`. Each type defines its roles, such as `read`, `write`, `append`, `owner`, `send` and `receive`.

```yaml
access:
  - {to: /finance/Service/export, role: read}           # another namespace
```

- In the same namespace, `uses` is enough. Another namespace needs the entry on the resource. `Secret` always needs it.
- The command is `kermanich`.

## Rules for every design
1. **The contract is the protocol.** Products appear only as implementations, and it must be possible to replace them.
2. **No annotations and no string maps.** Settings are typed fields, or the typed `provider` block.
3. **Class grades:** `dev` (one machine, may lose data, tiny), `production` on our own nodes, and `production` in a cloud. **A production grade without any cloud is required.** Each class states its promises from this list, and the plan compares them with `requires`:
   - `survives`: `nothing`, `process`, `reboot`, `machine`, `zone`, `region`. It is about the service, not its content
   - `maxDataLoss` after such a loss (`all` for a `Cache`), and `maxDowntime`
   - `restoreWindow`: how far back any moment can be restored, or `restorePoints` for snapshots
   - `powerLoss`: `safe` or `losesLatest`, when every machine loses power at once
   - a type may add its own, such as `delay` for `Telemetry`

   `Pod`, `Config`, `NetworkPolicy`, `Identity` and `Route` have no class of their own. `Route` takes it from its `Entry`, `Identity` from the installation.

   In a cloud, "production" may mean our own engine on cloud machines. That is so for `Queue` on Google and Azure, and for `Stream` on Azure.
4. **Swapping the class** is *live*, *starts empty*, or a *planned migration*. Never delete and recreate.
5. **The address belongs to kermanich**, and so does the credential. Programs never see a vendor's host name. Managed services break this in three ways: certificates that name only the vendor's host, S3 signatures that cover the host name, and Kafka brokers that announce their own addresses. So `Postgres` and `Bucket` have a small front in clouds. `Stream` on Google and Event Hubs is an accepted exception.
6. **One writer per field.** Say what this resource owns and what it leaves to others.
7. **Day 1, 2 and 3 operations are part of the type.** Each one declares its effect: changes the spec, acts and changes only status, creates a new resource and proposes a cutover, holds an expiring claim, or opens a session.
8. **Say which operations lose data.** Those need a signature. Anything not declared counts as losing data.
9. **Missing never means delete, and for data it never means recreate.**
10. **Running things keep running** with the control plane, Git or a neighbour down. No program needs the control plane's permission to continue, and a node restarts its copies alone, also after a reboot. Inside an installation there is no time limit. Outside there is, because others check expiry dates: public certificates end, and access to clouds lasts 12 to 30 hours once a cell can no longer sign (OpenBao and the couriers gone too).
11. **The core stores little:** copies and similar mass items are small rows, not objects. Heartbeats, metrics and logs never enter the core's log.
12. **No Kubernetes API, CSI, CNI or Terraform provider.** Our own code is Rust; in-kernel eBPF is C. We run whole proven engines such as PostgreSQL, Envoy, Valkey, Kafka or OpenBao and write the operations around them. What we ship needs a licence that fits an Apache-2.0 product. State each engine's licence and how healthy its project is.
13. **Small:** give idle memory and CPU for the `dev` and the self-hosted `production` class.

## Who owns what
- **`Pod`** owns containers, start order, health checks, resources, files, and what a container may do to itself. It knows nothing about copies, and cannot reach the host.
- **`NodeService`** alone can ask for access to the host, under a signed grant.
- **`Service`** owns the number of copies, the version split, scaling, disruption limits, and the internal address with load balancing. The split is the only source of traffic shares between versions; `Route` follows it.
- **`StatefulService`** owns lasting names and addresses per copy, and the order of changes. It decides *when* an old copy must be cut off. `Postgres`, `Stream` and `Bucket` are built on it, but their own controllers or engines decide about failover.
- **`Route`** owns outside traffic, TLS termination and path rules. It asks `Domain` for names and certificates.
- **`Domain`** owns DNS records and certificates for host names, public and internal.
- **`NetworkPolicy`** owns permission to connect. `uses` implies the matching permission, so a declared dependency works without writing a policy.
- **`Volume`** owns disks, snapshots and who may write. It *performs* the cut-off and returns the proof. Elapsed time is never proof that a writer is dead.
- **`Config`** and **`Secret`** own values and their versions. A new version rolls out like a new version of the workload, with two exceptions. A workload may declare that it reloads a `Config` without a restart. And going back to an older program **keeps the current secrets**, because old ones may be revoked.
- **`Identity`** owns who a workload is, and its certificate as a workload. Grants to use a resource live on that resource.
- **Data resources** own their engine, failover, backups and credentials. Backups go to a `Bucket` that must not depend on the thing being backed up.
- **`Telemetry`** owns collection and destinations. Rollout checks read from it, and "no data" is never "healthy".

## Outline of every design
1. **What it is**, and what it is not
2. **Contract:** protocol and versions
3. **Example**, as short as a normal user would write it
4. **Fields:** meaning, default, and whether a change happens in place, restarts, or migrates
5. **Classes:** dev, self-hosted production, AWS, Google, Azure, with implementation, promises and footprint
6. **How it works on our own nodes**
7. **Operations:** day 1, 2 and 3, with effect and possible data loss
8. **Swapping the class**
9. **When things fail**
10. **What operating this has taught others:** real incidents and day-2 pain from Kubernetes and from the managed cloud versions, each with its source and the design decision it led to
11. **Prior art read:** repository, file and commit, what we take and what we do differently
12. **Hardest problems and cost**
13. **Needs from others:** what this design expects from other base resources and the core
14. **Open questions**, each with a recommendation

## What the designs found missing
These belong to the core or the nodes. Almost every design depends on them, and none has an owner yet.

1. **`Node` and node groups:** joining, labels, drains, releases of image and agent, the image store on each node, access to a machine's power control. `Pod`, `NodeService`, `Registry` and `Identity` ask for it outright, and five more need something from it.
2. **The network between nodes:** addresses of copies, encryption, the internal name resolver, the datapath and its Envoy, the node's own firewall. `Service` and `NetworkPolicy` ask for it outright. `StatefulService` and `Domain` need it too.
3. **OpenBao and the courier** run beside the core, and `Secret`, `Identity`, `Domain`, `Postgres` and `Registry` use them. OpenBao stores values and signs. The courier, a small process of ours, checks placement and `access`, fetches, and encrypts for one node. The design is in [`secret.md`](secret.md), section 6. Still open: how a value reaches a second cell. **The courier is security-critical code that needs an outside review** before it guards other people's data.
4. **One migration procedure** for changing the class of data: copy, catch up, compare, short pause, switch, way back.
5. **One health question** with five possible answers, defined in [`telemetry.md`](telemetry.md). Rollouts, alerts and upgrades should all ask it the same way.
6. **One schedule type** for jobs, backups and maintenance windows, defined in [`job.md`](job.md).

## What production without a cloud costs
Memory on each of three machines before any program of yours runs, two disks each. All numbers are estimates or the engines' own minimums, and kermanich's core is not counted.

| Part | Per machine | Needed when |
|---|---|---|
| `Bucket` on Ceph | 14–22 GiB | always, because backups need it |
| `Stream` on Kafka | 5 GiB | you use streams |
| `Queue` on RabbitMQ | 0.4 GiB idle, 4 GiB reserved | you use queues |
| `Postgres`, per database | 0.25 GiB | per database |
| OpenBao | about 0.1 GiB measured idle, 0.5 GiB reserved | always |
| `Telemetry`, `Entry`, node programs | about 0.7 GiB | always |

So a small site needs machines with 32 GiB at the very least, better 64 GiB, and **Ceph is most of it**.

## Decisions for the owner
The designs ask 93 questions, each with a recommendation. Most can be accepted as written. These eight change the shape of the system; numbers 1, 2 and 5 are decided. Decisions 1, 2, 3 and 6 each concern one [add-on](../IDEA.md), not the core, so they can wait and can be changed later:

| # | Question | Recommendation |
|---|---|---|
| 1 | Is Ceph acceptable as the only production engine for `Bucket`? | **Decided on 2026-12-21: Ceph, but volumes first.** Production buckets are S3 on AWS; own hardware has none yet. The recommendation had been yes, with RustFS as a visible preview: it is Rust, Apache-2.0 and a fraction of the size, but version 1.0 is three months old and still fixes bugs that lose or corrupt data |
| 2 | A second storage engine (DRBD) for `Volume`, as its design proposes? | **Decided on 2026-12-21: no DRBD.** Network storage began with NFS and AWS disks, and volumes on a Ceph cluster that you already run follow. The recommendation had been to let Ceph serve replicated volumes too, if we must run it anyway. Each of DRBD's last four releases fixed silent divergence or lost writes, and it needs an extra kernel module. The price: backups then need a second Ceph or another site, which `Bucket` asks for anyway |
| 3 | `Queue`: AMQP 1.0 on RabbitMQ, or Kafka's queue mode? | AMQP 1.0, built last. Look at Kafka again when its C client leaves preview and it can retry with a delay |
| 4 | Network closed by default, with `uses` as the permission? | Yes. Imported systems start in report mode |
| 5 | Write our own secret store and identity signers instead of OpenBao and SPIRE? | **Decided on 2026-12-19: OpenBao** stores secrets and signs certificates and tokens, unmodified and outside the cluster. Ours is only the courier. SPIRE is not used |
| 6 | Patroni and etcd inside `Postgres`, written in Python and Go? | Yes. They run as finished engines, like Postgres itself |
| 7 | Design `Node` and the node network next? | Yes, before any component spec |
| 8 | Accept that Azure is the weakest cloud at first? | Yes: no `Bucket`, and our own Kafka and RabbitMQ on its machines |
