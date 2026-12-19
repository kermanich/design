# Queue

**Decision:** `Queue` is its own type. Its contract is **AMQP 1.0**, and the engine is RabbitMQ. It is built last of the data resources, because most teams that think they need it can use the `Postgres` they already have.

Nothing here was tested. Facts we checked have a link. Numbers marked *(estimate)* are ours, and unlinked remarks about other products are general knowledge, not checked.

## 1. What it is

A durable list of work items. Each item goes to one worker, which confirms it, returns it, or declares it broken. Producers do not wait for workers.

**It is not:**
- a log. Several readers, replay and order per key belong to `Stream`.
- a workflow engine, a scheduler (`Job`), or a rate limiter.
- fan-out. One event for several consumers goes to a `Stream`, or to one `Queue` per consumer.

### When `Postgres` is enough
Use a job table and a library in your existing `Postgres` when all of these hold:
- producers and workers belong to one team and one database;
- it handles up to about 100 items per second *(estimate)*;
- nobody runs long transactions on that database.

So 50 items per second needs no second cluster. You also gain something no broker offers: the item and your data change in one transaction.

Two rules: never hold a transaction open while working, and put a limit on transaction age. The evidence is in section 10. Choose a `Queue` when producers and workers belong to different teams, when the rate is higher, or when a backlog must not slow the database.

This is a pattern, not a class of `Queue`: speaking SQL instead of AMQP would break the contract.

## 2. Contract

**AMQP 1.0** (ISO/IEC 19464) over TLS, login by password or certificate. RabbitMQ has had it as a core protocol since 4.0 and [recommends it for new applications](https://www.rabbitmq.com/docs/amqp).

| Worker answers | Effect |
|---|---|
| `accepted` | done, item deleted |
| `rejected` | broken, goes to the dead letters at once |
| `modified`, delivery failed | counts as a failed attempt, comes back after a delay |
| `released` | comes back, not counted. Use it when something downstream is broken, not the item |
| connection lost | comes back. A crash counts as a failed attempt |

A producer has delivered an item only when it receives `accepted`. Any other ending is unknown, so it sends again.

### What is promised
- **At least once.** An item can arrive twice, and two workers can hold it at the same time after a network fault.
- **No "exactly once".** No broker can make an outside effect happen once. Every item carries an ID, and the worker must tolerate seeing it again. The honest form is to store the ID and the result in one database transaction.
- **Order is roughly oldest first**, never guaranteed.
- **Nothing is dropped silently.** A full queue refuses new items. Expired and broken items become dead letters.

### What a queue needs that a log does not give

| Need | Level | Answer |
|---|---|---|
| Confirm single items | must | protocol |
| Retry with growing delay | must | without it, a short outage downstream turns the whole queue into dead letters |
| Dead letters with reason, and redrive | must | section 7 |
| Long-running items | must | held while the connection lives, up to `maxHold`. No renewal calls |
| A size limit that pushes back | must | `maxSize` |
| Delayed delivery, priority | nice | `features`. Classes may refuse |
| De-duplication by the broker | out | covers a time window only; workers must cope anyway |
| Order per key | out | `Stream` |
| Fairness and rate limits per tenant | out | use one queue per group. SQS [fair queues](https://docs.aws.amazon.com/AWSSimpleQueueService/latest/SQSDeveloperGuide/sqs-fair-queues-detailed.html) do this well, but nothing portable does |

### Protocols compared, December 2026

| Candidate | Programs speak it | Open engine | Two managed clouds | Move data | Verdict |
|---|---|---|---|---|---|
| **AMQP 1.0** | partly: maintained clients for Java, .NET, Go, JS, C/Python, Rust; far fewer programs than 0-9-1 | RabbitMQ (MPL-2.0), Apache Artemis (Apache-2.0) | Amazon MQ; Azure Service Bus speaks it but lacks must-haves (section 5) | drain | **chosen** |
| AMQP 0-9-1 | yes, the most: Celery and many others | RabbitMQ | Amazon MQ only | drain | declared extra |
| Kafka share groups | **Java only** per [Confluent](https://docs.confluent.io/platform/current/clients/share-consumers.html); the C library has a [preview](https://karafka.io/docs/Development-KIP-932-Rdkafka/) (second-hand) | Kafka, healthy | [MSK Standard from 4.2](https://docs.aws.amazon.com/msk/latest/developerguide/msk-share-groups.html); Google's notes [name only 3.7.1](https://docs.cloud.google.com/managed-service-for-apache-kafka/docs/release-notes) | `Stream` | not yet |
| SQS API | yes, very many | [ElasticMQ](https://github.com/softwaremill/elasticmq) (Apache-2.0): no replication documented | AWS; not Google or Azure | drain | no engine for production |
| NATS JetStream | own clients | Apache-2.0; the 2025 dispute [ended with the project staying in the CNCF](https://www.cncf.io/announcements/2025/05/01/cncf-and-synadia-align-on-securing-the-future-of-the-nats-io-project/) | none found | drain | fails test 3, and see Jepsen below |
| Redis streams | yes | Valkey | yes | drain | no delay, no dead letters, bounded by memory |
| Postgres table | SQL yes, but queue rules live in each library | PostgreSQL | yes | SQL | pattern, not a type |
| Google Pub/Sub API | Google's clients | emulator only | Google only | drain | fails three tests |

**The Kafka log.** Kafka 4.2 made share groups production-ready: single confirmation, 5 attempts by default, a 30-second lock that can be renewed. Version 4.4 (October 2026) [added dead letters](https://kafka.apache.org/blog/2026/10/22/apache-kafka-4.4.0-release-announcement/), without [redrive or retry delay](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1191%3A+Dead-letter+queues+for+share+groups). We found no delayed delivery or priority. MSK measures 1.5 times more broker CPU than with consumer groups on average, and up to 2 times. `Stream` may offer share groups as its own feature for teams that already run it. Look again when non-Java clients are stable, a retry delay exists, and two clouds run 4.4.

**The SQS API's legal position.** AWS publishes its API models under Apache-2.0, but there is no standard behind them and AWS changes them alone. Serving the API in a product needs a lawyer.

**What AMQP 1.0 costs us.** One more engine to operate, and existing 0-9-1 programs need `protocols`. Celery is the clearest case: its messaging library has [no AMQP 1.0 transport](https://github.com/celery/kombu/tree/main/kombu/transport). And nearly every class runs RabbitMQ, so the protocol protects against lock-in less than it seems.

## 3. Example

```yaml
kind: Queue
name: thumbnails
spec:
  maxWait: 2m
---
kind: Service
name: thumbnailer
spec:
  uses:
    - {ref: Queue/thumbnails, as: JOBS, access: receive}   # JOBS_URI, JOBS_ADDRESS, …
  scale: {min: 1, max: 40, on: [{queue: Queue/thumbnails, maxWait: 2m}]}
```

## 4. Fields

All of them change in place. None restarts a program or moves data.

| Field | Meaning | Default |
|---|---|---|
| `maxWait` | longest acceptable wait for a first attempt. Drives health and scaling | `5m` |
| `maxSize` | total bytes, dead letters counted separately up to the same limit. Full means "refuse", never "drop the oldest" | `1Gi` |
| `maxItemSize` | up to `1Mi`. Larger content goes to a `Bucket` | `256Ki` |
| `maxAttempts` | failed attempts before an item becomes a dead letter | `20` |
| `retryDelay` | `{min, max}`; the delay is `min` × attempts, capped at `max` | `10s`, `5m` |
| `maxHold` | a connected worker that has not answered by then loses the item | `30m` |
| `expireAfter` | waiting longer than this makes it a dead letter | never |
| `features` | list of `delayedDelivery`, `priority` | none |
| `protocols` | add `amqp-0-9-1` for existing programs. Ties the queue to RabbitMQ classes | `[amqp-1.0]` |

With the defaults a failing item is retried for about 32 minutes before it becomes a dead letter (10 s × (1 + … + 19)).

There is no engine version here. Many queues share one broker, so the version belongs to the class.

## 5. Classes

| | `dev` | `production`, own nodes | `production`, AWS | `production`, Google and Azure |
|---|---|---|---|---|
| Runs | RabbitMQ 4.4, one node | RabbitMQ 4.4, three nodes, quorum queues (Raft) | Amazon MQ for RabbitMQ [4.3](https://docs.aws.amazon.com/amazon-mq/latest/developer-guide/rabbitmq-43.html), three zones | same as own nodes, on cloud machines and disks |
| `survives` | `process` | `machine`; `zone` if spread over three | `zone` | `zone` |
| `maxDataLoss` for accepted items | all, if the machine is lost | 0 | 0 | 0 |
| `maxDowntime` *(estimate)* | restart | 30 s | 60 s | 30 s |
| `restoreWindow` | none | none | none | none |
| `features` | both | both | `priority`; `delayedDelivery` needs 4.4 | both |
| Footprint | 150 MiB idle, limit 512 MiB *(estimate)* | 3 × 4 GiB memory, 1 core requested, 4 allowed, 100 GiB SSD. Idle about 0.4 GiB and 0.05 core each *(estimate)* | from 3 × `mq.m7g.large` | as own nodes |

- **One broker per class binding, shared** by the queues below that namespace, with one RabbitMQ virtual host per namespace. A broker per queue would cost 12 GiB each.
- 4 cores and 4 GiB per node is the [upstream minimum](https://www.rabbitmq.com/docs/production-checklist). We request less CPU than that and allow the rest.
- **No backups.** Restoring yesterday's queue would repeat finished work. After losing everything, a queue starts empty, and the plan says so.

**Why not Azure Service Bus as a class?** It speaks AMQP 1.0, but:
- a hold lasts [at most 5 minutes](https://learn.microsoft.com/en-us/azure/service-bus-messaging/message-transfers-locks-settlement) unless the program renews it with a Microsoft-specific call;
- returned items go straight back to the front, with no delay;
- it [does not use `modified`](https://learn.microsoft.com/en-us/azure/service-bus-messaging/service-bus-amqp-protocol-guide).

Closing these gaps needs our own code in the data path, so it stays a concrete type, `AzureServiceBusQueue`. We know of no managed AMQP service from Google.

**Amazon MQ** restarts one node at a time in a weekly window, and [upgrades a broker by itself](https://docs.aws.amazon.com/amazon-mq/latest/developer-guide/rabbitmq-version-support.html) within 45 days after its version reaches the end of support. The plan shows that date.

**Engine health.** RabbitMQ is MPL-2.0, shipped unmodified as a container, and developed actively by Broadcom. Community patches cover a minor version for [about nine months](https://www.rabbitmq.com/release-information): 4.3 ends on 31 January 2027, 4.4 on 31 July 2027. Expect two minor upgrades a year.

## 6. How it works on our own nodes

- A `StatefulService` of three, on three machines, with local SSD `Volume`s. Every queue has three replicas, always.
- The controller sets limits through broker policies, so programs cannot change them. Programs get `send` or `receive` on named queues, and no right to create any.
- Dead letters are a second quorum queue, filled with RabbitMQ's [at-least-once strategy](https://www.rabbitmq.com/docs/quorum-queues). It keeps the original until the copy is safe.
- **Admission by size:** the sum of all `maxSize` values, counted twice for dead letters, must stay under 60% of one node's disk *(estimate for overhead)*. Otherwise the plan fails and names the class setting to raise. The broker's disk alarm is set to the node's memory size, not the 50 MB default.
- Programs should send and receive on separate connections, because a blocked sender also [blocks a receiver on the same connection](https://docs.aws.amazon.com/amazon-mq/latest/developer-guide/rmq-broker-instance-types.html).

### Health
The main number is `oldestWait`: the age of the oldest item **never yet attempted**. Items in retry are reported apart as `oldestRetry`, so one broken item cannot hide or fake a backlog. Also reported: `waiting`, `delayed`, `inProgress`, `deadLetters`, send rate, completion rate.

RabbitMQ has no such age metric that we could find. We stamp each item on arrival with its [timestamp interceptor](https://www.rabbitmq.com/docs/message-interceptors) and read the head of the queue with [`rabbitmq-queues peek`](https://www.rabbitmq.com/docs/man/rabbitmq-queues.8). Amazon MQ gives no shell, so there the age is computed as `waiting` ÷ completion rate and marked as estimated.

### Scaling a `Service` on a queue
Queue length is the wrong number. The right question is how much faster the workers must finish:

```
copies needed = copies now × (send rate + waiting ÷ maxWait) ÷ completion rate
```

The time per item cancels out, so nobody has to configure it. Rules:
- **Stop when it does not help.** If more copies did not raise the completion rate by at least half as much, the limit is downstream. Hold, and report `saturated`.
- Count `waiting` only. Items in progress already have a worker.
- If failed attempts exceed completions, hold. More workers would fail faster.
- No data means hold the current number, never zero.
- Scale in only after `waiting` stayed near zero for 5 minutes, and only copies that hold no item.
- From zero copies, any waiting item starts one.

`Queue` supplies the numbers; `Service` decides.

## 7. Operations

| Operation | Day | Effect | Can lose data |
|---|---|---|---|
| Change a limit | 1 | changes the spec | no. Lowering `maxSize` refuses new items, deletes nothing |
| `peek` | 2 | opens a session, read-only, audited, own permission, since items hold customer data. Not on Amazon MQ, where looking means taking | no |
| `redrive` | 2 | acts: dead letters go back, by reason, count and rate. The plan groups them by reason first | no, may duplicate |
| `pause send`, `pause receive` | 2 | claim that expires. The plan for `pause receive` shows when the queue will be full | no |
| `drain` | 2 | claim: refuse new items, let workers finish | no |
| `purge`, `purge dead letters` | 2 | acts. Exports to a `Bucket` first unless told otherwise | **yes, signature** |
| Rotate credentials | 2 | acts, old and new overlap | no |
| Upgrade the broker | 2 | changes the class; one node at a time, only while every queue has all replicas | no |
| Swap class | 3 | creates a new queue and proposes a cutover | no |
| Recover after losing the majority for good | 3 | acts, recreates the queues | **yes, signature** |
| Delete | 3 | stops senders, counts, then deletes. Empty with no dead letters: no signature | **yes, if anything is left** |

`pause receive` withdraws the right to receive and closes those connections. RabbitMQ has no softer switch that we know of, so workers must survive a refused connection.

## 8. Swapping the class

**A planned migration by draining, not copying.** No pause in sending.

1. Create the new queue. The plan shows item count, bytes, oldest age and expected duration.
2. Point the name at the new queue and refuse sends on the old one. A late sender gets an error, reconnects, and lands on the new queue. Nothing is lost, because senders resend what was not accepted.
3. Roll the workers copy by copy. Each finishes its items, restarts and connects to the new queue. Until the last one has moved, both queues are served without any change in the program.
4. A mover takes what is left: receive from the old, send to the new, wait for `accepted`, then accept on the old. A crash in between makes one duplicate. ID, arrival time and remaining delay are kept; the attempt count starts again. Dead letters move to the new dead letters.
5. When waiting, delayed, in progress and dead letters are all zero, the old queue may be deleted without a signature.

Before step 5 the same steps work backwards. Order is lost, and if the old broker is down its items wait until it returns. `dev` to `production` offers "start empty" as a shortcut.

## 9. When things fail

| Failure | What happens |
|---|---|
| Control plane, Git down | nothing. Scaling holds its last number |
| One machine lost | the other two continue. Its items come back within about 60 s |
| Majority lost | sends fail, deliveries stop. Nothing is lost if the machines return. Otherwise a signed recovery starts empty |
| Queue full | senders get `rejected`. Other queues are unaffected |
| Broker disk or memory alarm | **every** sender on that broker blocks. Admission by size exists to prevent this |
| Downstream broken | retries slow down, `saturated` or failing is reported, scaling holds |
| Worker hangs | loses the item after `maxHold`. RabbitMQ 4.3 [does not count this](https://github.com/rabbitmq/rabbitmq-server/releases/tag/v4.3.0) as a failed attempt, so an item that hangs every worker would loop forever. `oldestRetry` above 3 × `maxHold` raises an alert. Workers see the delivery count and can reject |
| Poison item | dead letter after `maxAttempts`, with the reason |
| Dead letters full | originals stay in the main queue, which then fills and refuses |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Amazon watches the age of first attempts. Dead-letter alarms "arrive too late". A cleared outage needs spare capacity to catch up | [AWS Builders' Library](https://builder.aws.com/content/3EuRcgkTP1MI0c7zM8W6HL3WIqA/avoiding-insurmountable-queue-backlogs) | `oldestWait` is the health number, `maxWait` sits in the spec, retries are measured apart |
| Work that outlasts the visibility timeout runs twice, and under load this can "fork-bomb" the service | same article | a hold follows the connection, not a short timer. `maxHold` is explicit and generous |
| RabbitMQ 3.8.15 added a confirmation timeout of 15 minutes, later 30. Long jobs broke after a patch upgrade | [user list](https://groups.google.com/g/rabbitmq-users/c/X-x3DKVJb8k) | we always set `maxHold` ourselves and never inherit an engine default |
| Slack's Redis queue hit its memory cap. Taking a job out also needed memory, so it stayed stuck after the cause was fixed | [Slack](https://slack.engineering/scaling-slacks-job-queue/) | no Redis engine. Every queue has `maxSize` and refuses well before the broker is full |
| One RabbitMQ node over its limit blocks senders on all nodes. Amazon MQ will not reboot a cluster in this state, and clearing can take hours | [RabbitMQ](https://www.rabbitmq.com/docs/alarms), [AWS](https://docs.aws.amazon.com/amazon-mq/latest/developer-guide/troubleshooting-action-required-codes-rabbitmq-memory-alarm.html) | admission by total size, one broker per class binding instead of one for the whole company |
| An AKS node drain evicted two RabbitMQ pods. The shutdown hook waited forever, because two queues had only two replicas | [user list](https://groups.google.com/g/rabbitmq-users/c/NqM29v9_H6M) | always three replicas. The quorum check runs **before** an eviction is granted and names the blocking queue |
| Postgres queue, long analytics transactions: at 800 jobs/s, 155,000 jobs queued and 300 ms per lock. At 50 jobs/s it stayed manageable | [PlanetScale 2026](https://planetscale.com/blog/keeping-a-postgres-queue-healthy), [first described 2015](https://brandur.org/postgres-queues) | the conditions in section 1, and the request to `Postgres` in section 13 |
| AWS says queue depth is "not a reliable metric to scale on", and that scale-in can stop a busy task | [ECS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/service-autoscaling-queue.html) | the formula in section 6. We add the `saturated` stop, which AWS does not have |
| RabbitMQ 4.0 removed mirrored queues. Queues cannot be converted in place. Kraken had to move messages between queues without downtime, in environments that peak at 8 million a day | [Kraken 2026](https://engineering.kraken.tech/news/2026/01/09/upgrading-rabbit-mq-without-breaking-celery-eta-tasks.html) | the mover is a built-in operation. It also covers engine changes that cannot happen in place |
| One unconfirmed item could pin gigabytes of disk before 4.3 | [CloudAMQP](https://www.cloudamqp.com/blog/quorum-queues-and-disk-space.html) | 4.3 is the oldest engine accepted, also on AWS |
| Pub/Sub, 8 January 2025: a bad permission change. Some ordered subscriptions stayed stuck until 23:09, 15 hours after the 73-minute outage. Backlog metrics were stale or missing | [Google](https://status.cloud.google.com/incidents/ghMho2Gka33Exr9UNavz) | no order per key. Missing numbers never change the number of copies |
| JetStream confirms before writing to disk, every two minutes by default. A simulated power failure lost 131,418 of 930,005 messages | [Jepsen 2025](https://jepsen.io/analyses/nats-2.12.1) | no NATS. Our own acceptance test must cut power, not only kill processes |
| Kafka 4.2.0, the first production release of share groups, had a critical deadlock, fixed in 4.2.1 | [Kafka](https://kafka.apache.org/42/getting-started/upgrade/) | wait before building on it |

We found no detailed public post-mortem about quorum queues on RabbitMQ 4. The newest features we rely on, delayed retry (April 2026) and delayed delivery (October 2026), have little production history.

## 11. Prior art read

| Source | We take | We do differently |
|---|---|---|
| `rabbitmq/cluster-operator` @ `878d1fda5a2f`, `internal/resource/statefulset.go:795` | wait for "quorum plus one", then drain the node | check before the eviction, not inside a shutdown hook that can hang |
| `kedacore/keda` @ `902770ad2d38`, `pkg/scalers/rabbitmq_scaler.go:729` | its "expected consumption time" mode: backlog over completion rate | a formula for copies, plus the stop rule. Its default mode counts items in progress as backlog (`:562`) |
| Terraform AWS provider @ `2e4ba701d503`, `internal/service/mq/broker.go` | the list of fixed choices: deployment mode, encryption, engine type | changing one is a drain to a new broker, not a replacement |
| Terraform Azure provider @ `0c50f4d4a0b4`, `servicebus_queue/r_schema.go` | – | de-duplication, sessions and partitioning are fixed at creation there. One more reason to leave them out |
| Kubernetes | – | has no queue type. KEDA and operators fill the gap |

## 12. Hardest problems and cost

- **Reading the oldest age** depends on `peek` showing our timestamp and on where delayed and returned items sit. Verify this first.
- **`released` may return without a delay.** RabbitMQ multiplies the delay by failed attempts, and `released` adds none. A worker that wants a pause can send `modified` with a time. Needs a test, because a fast loop against a broken downstream is the case `released` is meant for.
- **A hidden broker behind our name.** Amazon MQ's certificate carries Amazon's host name, so something of ours must end and reopen TLS.
- **Programs that declare their own queues**, which is common with AMQP 0-9-1. Without the right to create, they fail at start. We allow a matching declaration on their own queue and refuse a different one.
- **Dead lettering on Amazon MQ.** RabbitMQ's at-least-once strategy needs the stream feature, and Amazon MQ [does not support streams](https://docs.aws.amazon.com/amazon-mq/latest/developer-guide/rabbitmq-version-management.html). If it does not work there, that class cannot promise "nothing is dropped".
- **The stop rule** can misjudge noisy rates. It needs the simulator.
- **Work:** about 6 to 8 engineer-weeks for `dev` and self-hosted, 3 for AWS, then two engine upgrades a year *(estimate)*.

## 13. Needs from others

- **`Pod`:** an `ADDRESS` key next to the Service Binding keys, because AMQP needs a queue name, and `access: send` or `receive` on `uses`.
- **`Service`:** the scaling rules above, scale-in that picks idle copies, a stop signal with enough time to finish an item, and a roll of workers during a swap.
- **`StatefulService`:** three members on three machines, and a question to the owning controller before any planned eviction.
- **Core or `Service`:** a local endpoint that keeps our name in front of a managed broker, including TLS.
- **`Volume`:** disks that truly flush when asked. **`Bucket`:** a place for exports before a purge.
- **`Postgres`:** an alarm on the oldest open transaction, and a named read-only query that `Service` can scale on. Together these make the job-table pattern a supported path.
- **`Stream`:** keeps share groups as its own feature and does not call them a `Queue`.

## 14. Open questions

1. **Is one more engine worth it in the first version?** Recommendation: fix the contract now, build it after `Postgres`, `Bucket` and `Stream`, and drop it first if the first version must shrink. Cost: until then, teams on different databases have only `Stream`.
2. **Is depending on RabbitMQ acceptable?** One company leads it, and free patches last nine months. Recommendation: yes, and run the same conformance tests against Apache Artemis, so that the contract stays a protocol.
3. **Should AMQP 0-9-1 be offered?** Recommendation: yes, as a declared extra. Most existing programs need it, and without it adoption would be slow.
4. **May "production in a cloud" mean our own engine on cloud machines?** For Azure and Google it does here. Recommendation: yes, and say so in the README, instead of promising a managed version everywhere.
5. **A queue has no restore.** `IDEA.md` step 6 asks to "restore everything from backup". Recommendation: exempt `Queue` and `Cache`, and have every plan show it.
