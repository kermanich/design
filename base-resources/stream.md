# Stream

Linked facts were read in December 2026. *(estimate)* marks my own numbers. Nothing here was tested.

## 1. What it is

**One `Stream` is one named log: a Kafka topic.** Programs append records, and any number of readers replay them, each at its own position, until retention removes them. Records with the same key stay in order.

**The cluster is a second, separate thing.** A `Stream` never says which cluster it lives in. The class does:

| Type | Who writes it | What it is |
|---|---|---|
| `Stream` | application teams, in their own namespace | base resource: a topic, its retention, its grants |
| `KafkaCluster` | platform team, or a team that wants its own | concrete type for our nodes: brokers, disks, version. Siblings: `AWSMSKCluster`, `GoogleManagedKafkaCluster`, `AzureEventHubsNamespace` |

Many small teams use a class that points to a shared cluster. A team with its own cluster gets its own class, and its `Stream` files do not change.

**It is not** a work queue (see [`queue.md`](queue.md); section 2 lists what the engine offers), a database, a place for large files, or a schema registry.

## 2. Contract

**The Kafka protocol, for clients from version 2.1 on.** Kafka 4.0 [dropped older ones](https://kafka.apache.org/44/getting-started/upgrade/). The clouds do not offer the same Kafka, so there are two tiers. Features of the second tier are listed in `features`, and the plan fails if the class lacks one.

| Tier | Feature | Own nodes 4.4 | AWS MSK 4.2 | Google 3.7 | Event Hubs |
|---|---|---|---|---|---|
| **core** | produce, fetch, idempotent producer, headers, timestamps, classic consumer groups, compaction, no compression or gzip | yes | yes | yes | yes, with limits |
| extended | `transactions` | yes | yes | yes, old protocol *(inferred from 3.7)* | [preview](https://learn.microsoft.com/en-us/azure/event-hubs/azure-event-hubs-apache-kafka-overview) |
| extended | `newConsumerProtocol` (KIP-848) | yes | yes | no | not documented |
| extended | `shareGroups` (KIP-932) | yes | [Standard brokers only](https://docs.aws.amazon.com/msk/latest/developerguide/msk-share-groups.html) | no | not documented |
| extended | `codecs` (zstd, lz4, snappy) | yes | yes | yes | no |

- **Transactions need clients 4.0 or newer.** Jepsen showed that the older protocol can [lose writes and tear transactions](https://jepsen.io/analyses/bufstream-0.1.0) after a mere process pause. Kafka 4.0 [bumps the producer's epoch per transaction](https://kafka.apache.org/44/operations/transaction-protocol/) to fix this. I found no newer Jepsen report that confirms it.
- **Login is not part of the contract.** Own nodes and MSK offer SCRAM passwords, [Google does not](https://docs.cloud.google.com/managed-service-for-apache-kafka/docs/overview). Programs must read the mechanism from the delivered settings.
- **Promises hold for `acks=all`.** The server cannot force it. It is the default in the Java client and in librdkafka. librdkafka leaves idempotence off, so a retry can write a record twice.

**What the engine offers `Queue`:** share groups are [production-ready since 4.2](https://kafka.apache.org/blog/2026/02/17/apache-kafka-4.2.0-release-announcement/), and [4.4 added dead-letter queues](https://kafka.apache.org/blog/2026/10/22/apache-kafka-4.4.0-release-announcement/). Defaults are 5 deliveries (2–10), a 30 s lock that can be renewed, and 2,000 locked records per partition. There is no order, and AWS measured [1.5 to 2 times the broker CPU](https://docs.aws.amazon.com/msk/latest/developerguide/bestpractices.html). The weak point is clients: librdkafka 2.16 of October 2026 [still calls its support a preview](https://github.com/confluentinc/librdkafka/blob/v2.16.0/INTRODUCTION.md), and Confluent Cloud supports [Java only](https://docs.confluent.io/cloud/current/client-apps/sharegroups.html).

## 3. Example

```yaml
kind: Stream
name: orders
spec:
  retention: {time: 7d, size: 50Gi}
```

```yaml
# in the workloads
uses:
  - {ref: Stream/orders, as: ORDERS, access: write}
  - {ref: Stream/orders, as: ORDERS, access: read}
```

Delivered: `ORDERS_BOOTSTRAP_SERVERS`, `_TOPIC`, `_GROUP` (a prefix for consumer groups), `_SECURITY_PROTOCOL`, `_SASL_MECHANISM`, `_USERNAME`, `_PASSWORD`, `_CERTIFICATES`, `_RACK`.

With more control, and a cluster of one's own:

```yaml
kind: Stream
name: payments
spec:
  class: payments-own
  requires: {survives: zone}
  partitions: 24
  retention: {time: 30d, size: 500Gi}
  flush: disk
  features: [transactions]
  archive: {to: Bucket/backups, keep: 90d}
  access:
    - {to: /finance/ledger, role: read}
---
kind: KafkaCluster
name: payments
spec:
  version: "4.4"
  brokers: {copies: 3, spread: zone, disk: 2Ti, memory: 8Gi}
  moveLimit: 50MiB/s
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `partitions` | upper limit for parallel readers in a group | 12 | growing breaks key order, see section 7. **Shrinking is impossible in Kafka** and is refused |
| `order` | `perKey` or `none`: do readers rely on it? | `perKey` | in place; decides how `partitions` may grow |
| `keep` | `window`, or `latestPerKey` (compaction) | `window` | in place, **loses data** both ways |
| `retention.time` | how long records stay | `7d` | longer: in place. Shorter: **loses data** |
| `retention.size` | reserved space for one replica of the whole stream. The oldest records go when either limit is hit | `10Gi` | larger: in place, if there is room. Smaller: **loses data** |
| `maxRecordSize` | largest batch | 1 MiB | in place; readers must be raised first |
| `features` | extended features in use | none | in place, or the plan fails |
| `flush` | `replicated` or `disk`, see section 6 | `replicated` | in place |
| `archive` | copy to a `Bucket` | none | in place; removing it or keeping less **loses data** |
| `access` | other namespaces and what they may do | none | in place |
| `topicName` | fixed name for programs that hard-code one | generated | migration |

- **12 partitions** divides evenly by 2, 3, 4 and 6 readers. It costs 36 replicas. Google's SLA covers at most [4,000 replicas per broker](https://cloud.google.com/terms/managed-service-for-apache-kafka/sla); we use that as the cap, so three brokers hold about 330 default streams. `dev` uses the same number, so ordering bugs show up early.
- **`retention.size` is a reservation.** The plan refuses a stream when the sum would exceed 80% of the disks. It also shows what the size means: "at the current rate 50 GiB holds 3.1 days, not 7". For `latestPerKey`, Kafka does not enforce a size, so we raise an alarm and then slow the writers.
- **The segment length follows from retention,** because Kafka only deletes closed segments (section 10).
- Programs built on Kafka Streams create topics themselves. They get a name prefix and a limit. Those topics appear in the status, not as `Stream` objects.
- **Owned by others:** disks by `Volume`, copies and machines by `StatefulService`, certificates by `Domain`, identity by `Identity`.

## 5. Classes

### Which engine

| Engine | Licence and health | Verdict |
|---|---|---|
| **Apache Kafka 4.4**, KRaft mode | Apache-2.0, Apache foundation, three feature releases in 2026 | **production** |
| Redpanda | [Closed source since 26.3.1](https://www.redpanda.com/blog/r2-the-engine-of-engines) of 2026-11-20. The repository is archived, use is limited to 50 cores, and [redistribution is forbidden](https://docs.redpanda.com/streaming/current/get-started/licensing/redpanda-community-edition-license/) | excluded |
| AutoMQ | Apache-2.0, active, one vendor. Data lives in object storage. Its main branch is [still based on Kafka 3.9](https://github.com/AutoMQ/automq/blob/0049b84a4851257ba107005ccf8b3ec58549f8e4/gradle.properties). Low latency is [only in the paid edition](https://github.com/AutoMQ/automq) | not now: 3.9 predates share groups, and it depends on `Bucket` |
| WarpStream | commercial (Confluent, [now IBM](https://newsroom.ibm.com/2026-03-17-ibm-completes-acquisition-of-confluent,-making-real-time-data-the-engine-of-enterprise-ai-and-agents)), vendor runs the control plane | excluded: breaks rule 10 |
| Bufstream | commercial, [bought by CoreWeave](https://buf.build/blog/coreweave-acquires-bufstream) | excluded |
| Nisshi (was Tansu), in Rust | Apache-2.0, now owned by Solace. [No transactions, no KIP-848, no share groups](https://github.com/nisshi-io/nisshi/blob/c438ba5bb95b384d110b28c194af7e3d812ae15b/docs/compatibility.md) | watch, for `dev` |

**Kafka on object storage is not ready.** KIP-1150 was [accepted in March 2026](https://aiven.io/blog/kip-1150-accepted-and-the-road-ahead), but only as a goal. The designs, [KIP-1163](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1163:+Diskless+Core) and [KIP-1164](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1164%3A+Diskless+Coordinator), are still under discussion, and the 4.4 announcement does not mention them. The target write latency is about 500 ms. Tiered storage (old segments moved to a bucket) exists, but Kafka [ships no store plugin and excludes compacted topics](https://kafka.apache.org/44/operations/tiered-storage/). We leave it out of version 1.

**Our own engine in Rust: no.** Kafka's trunk defines 95 request types. The hard part is not the log but what sits on it: electing replicas after a power loss, three group protocols, transactions and compaction, all matching clients we do not control. Funded teams got this wrong: Jepsen found lost acknowledged writes in Bufstream and [seven safety problems in Redpanda](https://jepsen.io/analyses/redpanda-21.10.1). Getting it right would take a simulator, Jepsen, and years of production use. Rust goes into the controller, the planner for moves, and the archiver.

### Promises

| Class | Implementation | `survives` | `maxDataLoss` | `maxDowntime` | `restoreWindow` |
|---|---|---|---|---|---|
| `dev` | [`kafka-native`](https://github.com/apache/kafka/blob/5e46592d7c92eee6af5410cbb1c4040fe6e66de3/docker/native/README.md), one process for the whole installation | `process` | all, if the machine dies | restart | none |
| production, own nodes | Kafka 4.4: 3 controllers, 3 or more brokers, 3 replicas, 2 must confirm | `machine`; `zone` if spread over 3 | 0 | about 30 s per partition *(estimate)* | with `archive`: its `keep` |
| AWS | MSK Standard brokers, 4.2, 3 zones | `zone` | 0 | not stated; [SLA 99.9%](https://aws.amazon.com/msk/sla/) | same |
| Google | Managed Service for Apache Kafka, 3 zones | `zone` | 0 | not stated; [SLA 99.95%](https://cloud.google.com/terms/managed-service-for-apache-kafka/sla) | same |
| Azure | **our own Kafka on Azure nodes** | `zone` | 0 | as own nodes | same |
| Azure, `limited` | Event Hubs Premium | `zone` | not stated | not stated | same |

- **Footprint.** `dev`: KIP-974 measured a peak of [about 250 MB](https://cwiki.apache.org/confluence/display/KAFKA/KIP-974:+Docker+Image+for+GraalVM+based+Native+Kafka+Broker), against 1 GB for the JVM. Idle is less. The image is experimental and meant for development only. **Production, idle:** about 1 GiB per controller and 4 GiB per broker, so 15 GiB and half a core for the smallest cluster *(estimate)*.
- **Kafka runs on the JVM.** That is the price of the only complete engine that is open and not tied to one vendor.
- **What Google lacks:** it runs [3.7.1 and does not upgrade minor versions by itself](https://docs.cloud.google.com/managed-service-for-apache-kafka/docs/overview). No share groups, no new consumer protocol, no SCRAM, and Google [decides when brokers restart](https://docs.cloud.google.com/managed-service-for-apache-kafka/docs/limitations).
- **What Event Hubs lacks:** gzip only, transactions in preview, records up to 1 MB, 100 partitions per stream, 90 days, and [12 authorisation rules per namespace](https://learn.microsoft.com/en-us/azure/event-hubs/event-hubs-quotas). That is why it is not the default.

## 6. How it works on our own nodes

- **Two `StatefulService`s with `order: owner`:** three controllers and the brokers, as separate processes, because Kafka [advises against combining them](https://kafka.apache.org/44/operations/kraft/) in critical setups. Small sites put both on the same three machines. A replaced controller is removed from and added to the voters explicitly.
- **Local disks.** Kafka replicates by itself, so replicated volumes would pay twice.
- **No proof is needed before a new leader is elected.** Kafka numbers each leadership and rejects the old one. So failover works without the control plane.
- **Addresses.** Kafka tells clients the address of every broker, so each one gets a lasting kermanich name, plus one name for the start list. On MSK we set [`custom.advertised.listeners`](https://docs.aws.amazon.com/msk/latest/developerguide/custom-domain-names.html), which needs a load balancer. **I found no such setting for Google or Event Hubs,** so programs there see vendor names at run time, though never in Git (open question 3).
- **Access.** `access: read` in `uses` becomes a Kafka access rule for this workload on this topic and its group prefix. Other namespaces need an entry in `access`.
- **Credentials: one SCRAM user per workload, over TLS.** Certificates from `Identity` would be nicer, but Java clients [read them once at start](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1288:+SSL+Hot+Reload+for+Kafka+Clients), and the fix is still under discussion. Short-lived certificates would force restarts. Kafka stores one password per user, so rotation creates a second user, rolls the workload, then deletes the first.
- **Moves.** Our planner computes them and the plan shows them. What was approved is what runs. Strimzi may [recompute a rebalance after approval](../research/commands_ledger_day2.md). We give up the finer balancing of Cruise Control, and save a second JVM service.
- **Unclean election is off** (a replica that missed records may not become leader). [Eligible leader replicas](https://kafka.apache.org/44/operations/eligible-leader-replicas/) stay on. They keep a replica that just lost its disk cache from erasing everyone else's data.

### What exactly is promised

With `acks=all`, 3 replicas and 2 confirmations:

| Event | `flush: replicated` | `flush: disk` |
|---|---|---|
| Broker process dies | nothing lost | nothing lost |
| One machine or disk dies | nothing lost | nothing lost |
| Two replicas gone | writes stop, nothing lost | same |
| **Power fails for all machines at once** | **the latest acknowledged records can be lost** | nothing lost, if the disks come back |

By default Kafka [confirms without fsync](https://kafka.apache.org/44/operations/hardware-and-os/) and relies on replicas failing at different times. One room with one power feed breaks that assumption. The loss can reach about half a minute *(estimate, from Linux write-back defaults)*. `flush: disk` sets `flush.messages=1`. The flush happens inside the append, before the confirmation (`UnifiedLog.java:1300`), so two disks hold the record. That is read from the code, not tested. It costs one fsync per batch and wants SSDs with power-loss protection.

After such a failure Kafka elects the last known leader by itself, even with unclean election off (`PartitionChangeBuilder.java:302`). We show `possibleLoss` in the status instead of reporting healthy.

## 7. Operations

| Operation | Effect | Loses data? |
|---|---|---|
| Create; adopt an existing topic | new; adopts in place | no |
| Grow `partitions`, `order: none` | spec, in place | no |
| **`repartition`**, for `order: perKey` | new stream and cutover | no |
| Shorten retention, shrink size, change `keep` | spec | **yes**. The plan shows the bytes and the oldest record left |
| `reset-position` of a group, to a time, offset, start or end | acts; the group must be stopped | no record is lost. Moving forward **skips** records: the plan counts them, and the old position is kept for 30 days |
| `delete-records` before an offset; delete the stream | acts; spec | **yes** |
| `restore` from the archive | new stream and cutover | no |
| `rotate-credentials` | acts | no |
| `add-broker`, `rebalance`, with `moveLimit` | spec; acts | no |
| `remove-broker`, `replace-broker` | spec; acts | no, or it is refused |
| `upgrade` the cluster | spec, in two steps | no |
| `force-leader` | acts | **yes** |
| `pause-moves`, `pause-upgrade` | expiring claim | no |

**Growing a stream with keys.** Kafka sends [a key to a different partition afterwards](https://kafka.apache.org/44/operations/basic-kafka-operations/) and moves no old records. A reader can then see new records of a key before old ones, and a compacted topic can keep two values. So with `order: perKey` the plan offers `repartition`: create the larger stream, stop writes, wait until every group has read to the end, then switch. Old records stay readable in the old stream. The pause lasts as long as the slowest group is behind. Setting `order: none` first says "I do not care".

**Upgrade.** Restart brokers one at a time, with the active controller last. A broker may stop only if each of its partitions keeps two confirmed replicas. After a watch period, a second step finalises the version. That step is [often one-way](https://kafka.apache.org/44/getting-started/upgrade/), and the plan says so.

**Replace a broker.** The new one gets a new number, so the copy is an ordinary, speed-limited move. It leads nothing until it has caught up.

**Lag** is reported in records and in seconds, with a third value: does the committed position still move? It goes to `Telemetry`, never to the core's log. We do not restart readers for it.

**Schemas are not part of this type.** The registry interface belongs to a product, not to the Kafka protocol. Run [Apicurio](https://github.com/Apicurio/apicurio-registry) or [Karapace](https://github.com/Aiven-Open/karapace), both Apache-2.0 and active, as a `Service`.

## 8. Swapping the class

**A planned migration.** Create the target with the same partition count, copy, sync positions, stop writes, wait for zero lag, switch `uses`, restart the clients. The old stream stays read-only until it is retired.

| Copier | Direction | Offsets | Transactions |
|---|---|---|---|
| [MirrorMaker 2](https://kafka.apache.org/44/operations/geo-replication-cross-cluster-data-mirroring/) | any to any | **differ**; group positions are translated | exactly-once into the target only |
| [MSK Replicator](https://docs.aws.amazon.com/msk/latest/developerguide/msk-replicator.html) | any Kafka to MSK | group positions synced | not documented |
| [Cluster Linking](https://docs.confluent.io/cloud/current/multi-cloud/cluster-linking/index.html) | Kafka 3.0+ to Confluent | same | not supported |
| [Cluster Mirroring, KIP-1279](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1279%3A+Cluster+Mirroring) | to Apache Kafka | **same**, topic IDs too | not across clusters |

**Now:** MirrorMaker 2 as a temporary `Job`. **Later:** Cluster Mirroring towards our own nodes. It is accepted and in Kafka's trunk (4.5), but not in 4.4.

**What breaks:**
- Programs that store offsets outside Kafka, such as Flink jobs. The plan asks for them, because we cannot see them.
- Exactly-once chains. They must read to the end and commit before the switch.
- State of Kafka Streams programs. It is rebuilt from the copied input.
- Anything in `features` that the target lacks. The plan stops there.

## 9. When things fail

| Failure | What happens |
|---|---|
| A broker stops answering | new leaders after 9 s (Kafka's default). After 10 min we ask to replace it if its disk is gone |
| Two of three replicas are down | writes to those partitions fail, reads go on. If the disks are lost for good: signed `force-leader` |
| A disk reaches 85%, then 95% | alarm, then writers are slowed. Each broker keeps a 2% reserve file, because a full one cannot even start |
| The controller majority is lost | leaders keep serving; no new leader can be elected |
| Core, Git or engine down | everything runs, including failover. No moves, no new users |
| A client opens connections without end | stopped by limits per address and per user |
| Cluster object missing in Git | nothing is deleted |

**Backup.** Replicas and long retention do not protect against a delete. Kafka has no backup of its own. `archive` runs our own reader, which writes record batches and group positions to a `Bucket` about once a minute, so a restore can lack the last minute. A restore creates a new stream with **new offsets** and a translation table. Aborted transactions are not archived.

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| A zone-failure exercise ended with a cleanup step that destroyed brokers holding the only current copies. Positions and metadata topics were hit too. One partition lost everything, and recovery took until day 12 | [Honeycomb, Dec 2025](https://honeycomb.io/blog/incident-report-exercises-cleanups-and-evacuations) | `remove-broker` checks every partition, internal topics included, and refuses. There is no other way to remove one. `archive` exists |
| Undersized brokers failed. Refilling them saturated the network, the automatic balancer made it worse, and a broker with a truncated log became leader | [Honeycomb, migration](https://www.honeycomb.io/blog/kafka-migration-lessons-learned) | no automatic balancing; moves have a limit; the plan checks that the cluster can carry the load with one broker less |
| A bug created 4.2 million producers an hour. Brokers ran out of memory, twice in one day. The status page automation had to be decoupled | [PagerDuty, Aug 2025](https://www.pagerduty.com/eng/august-28-kafka-outages-what-happened-and-how-were-improving/) | limits per user and address by default; alarm on heap and producer count. Kafka [cannot cap producer IDs yet](https://cwiki.apache.org/confluence/display/KAFKA/KIP-936:+Throttle+number+of+active+PIDs). `Telemetry` must not depend on `Stream` |
| Adding servers pushed the whole front-end fleet over a thread limit. Restarting took most of a day | [AWS Kinesis, Nov 2020](https://aws.amazon.com/message/11201) | no cluster for the whole organisation: at most one shared cluster per cell, with a cap |
| Unclean election was on by default. Records on a quiet topic stayed 7 days instead of 36 hours. Positions of quiet groups expired, and everything was read again | [Datadog](https://www.datadoghq.com/blog/kafka-at-datadog.md) | unclean election off and shown; segment length derived from retention; positions kept at least as long as the longest retention |
| Kubernetes drains the next node before the last broker has caught up | [Strimzi Drain Cleaner](https://github.com/strimzi/drain-cleaner) | a drain asks this controller through `mayStop` |
| A volume on a local disk stayed bound to a dead machine, so the broker could not start. Rolling updates also ran ahead of the load balancer's checks | [Grab](https://engineering.grab.com/kafka-on-kubernetes) | a lost disk means `replace-broker`, not waiting. The next restart waits until the broker answers on its client address |
| Replacing a broker caused an outage. Replication limits had no visible effect in their tests, and a readiness check turned latency into downtime | [Wikimedia, 2024](https://phabricator.wikimedia.org/T373189) | move leadership away first; replacement as a move; **measure** that the limit works before relying on it |
| A health check on reader progress set off restarts, which caused rebalances and more restarts | [Cloudflare, 2023](https://blog.cloudflare.com/intelligent-automatic-restarts-for-unhealthy-kafka-consumers/) | we report progress and never restart for it |
| MSK disks [only grow, once in six hours](https://docs.aws.amazon.com/msk/latest/developerguide/msk-autoexpand.html); shrinking means a new cluster. [Patching restarts brokers](https://docs.aws.amazon.com/msk/latest/developerguide/patching-impact.html), and clients [need an address in every zone](https://docs.aws.amazon.com/msk/latest/developerguide/bestpractices.html) | AWS | disk growth is marked one-way in the plan; the delivered start list always covers all zones |
| Event Hubs delays Kafka clients over their quota, mostly [without showing it in its own metrics](https://learn.microsoft.com/en-us/azure/event-hubs/apache-kafka-troubleshooting-guide). Position commits are limited to 2 a second per partition | Azure | class `limited`; throttle time must be read from the clients |
| Full data disks kept brokers from starting, so a shorter retention could not take effect | [Azure HDInsight](https://learn.microsoft.com/en-us/azure/hdinsight/kafka/kafka-troubleshoot-full-disk) | `retention.size` is a reservation, plus the reserve file |

I found no usable public report on the move from ZooKeeper to KRaft. We start on KRaft and import older clusters only by copying.

## 11. Prior art read

| Source | What we take | What we do differently |
|---|---|---|
| Strimzi `ebf5f04a6a7f`, `KafkaRoller.java`, `KafkaAvailability.java` | restart only when every partition keeps enough replicas; active controller last | Strimzi passes over topics without spare replicas with a debug message (lines 114–118). Our plan lists them as downtime |
| Strimzi, `BrokersInUseCheck.java` | no removal of a broker that holds replicas | removal includes the move |
| Strimzi, `BatchingTopicController.java` and [its redesign](https://strimzi.io/blog/2023/11/02/unidirectional-topic-operator) | one direction only. Syncing topics both ways was given up | `Stream` lives in the team's namespace; Strimzi's must sit in one namespace per cluster. No finalizers that block deletion |
| Strimzi, `ScramCredentialsOperator.java` | SCRAM-SHA-512 | two users during rotation instead of overwriting |
| Kafka `5e46592d7c92` (trunk), `UnifiedLog.java`, `PartitionChangeBuilder.java`, `ShareGroupConfig.java`, `DeleteTopicsRequest.json` | defaults and behaviour above; deleting by topic ID, so a late delete cannot hit a new topic | – |
| Terraform AWS `2e4ba701d503`, `kafka/cluster.go:58`, `kafka/topic.go:93` | partitions grow in place | lowering `kafka_version` **replaces the cluster**, and changing `replication_factor` **replaces the topic**. We refuse both |
| Terraform Google `e0751db135cc` and Azure `0c50f4d4a0b4` | Azure refuses fewer partitions, and any change on Standard | same for our plan |

## 12. Hardest problems and cost

1. **Restore and migration change offsets.** Every program that keeps its own offsets is affected. Only copiers inside the brokers avoid this: Cluster Linking towards Confluent, and later Cluster Mirroring towards Apache Kafka.
2. **Cutover without losing order.** It needs a write stop that covers writers we do not know. We withdraw write access, which shows up as errors.
3. **Moves that do not hurt.** The limit, the planner and the headroom check must be tested under load.
4. **Upkeep.** Kafka ships about every four months, and [supports a version for about 12 months](https://docs.aws.amazon.com/msk/latest/developerguide/supported-kafka-versions.html). Each needs a full upgrade test.

**Cost in running:** 15 GiB of memory before the first record, three copies of all data, and paid traffic between cloud zones. Readers fetch from the nearest replica to reduce it; that is what `_RACK` is for.

**Before this is called production:** cut power to all machines under load with `flush: disk`; kill brokers during moves; fill a disk; run Jepsen's transaction test against 4.4; restore an archive onto empty machines.

## 13. Needs from others

- **`StatefulService`:** `order: owner`, `mayStop` during drains, a new number for an empty disk, spreading over zones.
- **`Volume`:** class `local`, online growth, "other copies hold the data" for a lost disk.
- **`Service`:** a lasting address per broker, reachable from outside the cell where granted. Rollouts of readers in small batches: AWS [warns against restarting all clients at once](https://docs.aws.amazon.com/msk/latest/developerguide/bestpractices-kafka-client.html).
- **`Domain`:** certificates for broker names that can be renewed **while the core is down**, or that last at least a year. Otherwise rule 10 fails on the day they expire.
- **`Pod`:** the zone as a variable, more delivered keys than the README lists, and `access` in `uses`.
- **`Telemetry`:** must not run on `Stream`.
- **`Bucket`:** an archive target outside the cluster's own machines.
- **`Identity`:** a stable workload ID for access rules.
- **Core:** two values in a class beyond the implementation name: the cluster it points to and the features it offers.

## 14. Open questions

1. **Is one `Stream` a topic, with `KafkaCluster` as a visible second type?** Recommended: yes. Hiding the cluster would hide the cost, the upgrade and the shared fate. The README should mention it.
2. **The README has no promise for "all machines lose power at once".** `survives: zone` does not cover a single room. Recommended: add `powerLoss: safe / loses latest` for all data types, keep `flush: replicated` as the default, and warn when all brokers share one zone.
3. **Vendor addresses on Google and Event Hubs break rule 5.** A proxy that rewrites addresses exists (Envoy's filter is [in contrib builds only](https://www.envoyproxy.io/docs/envoy/latest/configuration/listeners/network_filters/kafka_broker_filter)), but every byte would pass through it. Recommended: accept the exception. A migration restarts the clients anyway.
4. **Our own Kafka as the default on Azure?** Recommended: yes, with Event Hubs as a class that must be chosen by name. It costs operating brokers where a customer might expect a managed service.
5. **Must a production stream have an `archive`?** `IDEA.md` wants everything restorable onto empty hardware, and Kafka cannot do that alone. Recommended: not required, but the plan says "cannot be restored" until it is set.
