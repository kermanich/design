# Cache

Design, 2026-12-19. Nothing here was tested. Numbers marked *(est.)* are my estimates.

## 1. What it is

A `Cache` is a fast in-memory store over the Redis protocol. **Its content may disappear at any time, and kermanich acts accordingly:** it is never backed up, and some planned changes empty it.

**It is not a database.** People keep sessions, locks and queues in Redis and then depend on them. The type makes that visible in five ways:

1. **There is nothing to switch on.** No persistence, backup or restore field, in any class. `maxDataLoss` is always `all`, so a `requires` that asks for less fails the plan and names the right resource.
2. **The `dev` class forgets on every restart.** A program that cannot live with an empty cache breaks on a laptop, not in production.
3. **The plan says it in numbers.** Any step that empties a cache prints `STARTS EMPTY`, the number of keys, the consumers, and the hits per second that will become misses.
4. **kermanich looks for database use:** keys without an expiry, blocking list reads, streams with consumer groups, `WAIT`. The status shows `looksLikeDatabase` with reasons. It is a heuristic.
5. **If that flag is set, a step that empties the cache waits until a person confirms it.** Otherwise it just runs. Neither needs a signature, because the type never promised to keep the content.

| You keep in Redis | In kermanich |
|---|---|
| Rendered pages, query results | `Cache` |
| Sessions | `Cache` if losing them means "log in again", otherwise `Postgres` |
| Locks | `Cache` only to avoid duplicate work. If two holders would do damage, `Postgres` |
| Rate limits, counters | `Cache` if a reset is harmless, otherwise `Postgres` |
| Jobs / event log | `Queue` / `Stream` |
| Balances, idempotency keys | `Postgres` |

**Durable use is refused, not offered as a grade.** It swaps by migration instead of starting empty, so it would be another resource. Today that resource fails two of the four tests in `IDEA.md` section 11:
- AWS alone offers writes without loss, since June 2026 ([ElastiCache durability](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/durability.html)). Azure logs [once per second](https://learn.microsoft.com/en-us/azure/redis/how-to-persistence). Google says acknowledged writes [may be lost](https://docs.cloud.google.com/memorystore/docs/valkey/ha-and-replicas).
- Open-source Valkey has no synchronous replication yet; it is [reported as in development](https://www.efficientlyconnected.com/valkey-9-2-release-forkless-replication-ai-infrastructure/) (second-hand).

Who needs it now uses the concrete AWS type.

## 2. Contract

**RESP2 and RESP3 with the Redis 7.2 command set, database 0 only, without administration commands and modules.** 7.2 is the last BSD-licensed Redis and the base of Valkey, so all implementations share it.

| | Version, December 2026 | Licence |
|---|---|---|
| Valkey | [9.2](https://valkey.io/topics/releases/), since 2026-11-19 | BSD-3 |
| Redis | 8.12.2 | [RSALv2, SSPLv1 or AGPLv3](https://redis.io/legal/licenses/), at your choice, since 8.0 |
| AWS ElastiCache | [Valkey 7.2 to 9.2](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/supported-engine-versions.html) | managed |
| Google Memorystore | [Valkey 7.2 to 9.1](https://docs.cloud.google.com/memorystore/docs/valkey/supported-versions) | managed |
| Azure Managed Redis | [Redis Enterprise 7.4](https://learn.microsoft.com/en-us/azure/redis/overview), 8.2 in preview, no Valkey | managed, closed source |

- **Newer commands are denied, also in `dev`.** Otherwise a program works on Valkey 9.2 and fails on Azure. In the Valkey 9.2.2 source, 59 of 451 command entries are newer than 7.2. We generate the access rule from that list. Azure's access keys cannot carry such a rule, so there it is only a promise.
- **The next level** will probably add expiry of hash fields (`HEXPIRE`). [Redis 7.4](https://redis.io/docs/latest/commands/hexpire/) and Valkey 9.0 have it, so each cloud offers a version with it.
- **Modules** (search, JSON, vectors) are outside the contract. Redis 8 and Valkey ship different ones.
- **One database per cache,** because Azure [blocks `SELECT`](https://learn.microsoft.com/en-us/azure/redis/configure). Programs that use database 1 by default need a setting changed. Make one `Cache` per purpose instead.

**Cluster mode is a different contract, so it is shown, not hidden.** With `shards` above 1, clients must follow redirects, and commands on several keys work only within one hash slot. One address can be the entry point for both kinds of client, but a cluster client then talks to each node directly. Proxies do not close the gap: Azure's can become the bottleneck and still rejects [most cross-slot commands](https://learn.microsoft.com/en-us/azure/redis/architecture). Valkey rejects them even when one node holds all slots (`src/cluster.c`, `getNodeByQuery`). A consumer must therefore declare `cluster: true`, or the plan fails.

## 3. Example

```yaml
kind: Cache
name: pages
spec:
  memory: 2Gi
```

```yaml
uses:
  - {ref: Cache/pages, as: CACHE}    # CACHE_URI=rediss://…
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `class` | implementation | from namespace | starts empty |
| `memory` | space for data, not the container limit | 64 MiB in `dev`, else 1 GiB | in place if the node has room, else copy by copy. Shrinking evicts |
| `whenFull` | `evict`: drop the least recently used key, with or without expiry. `refuse`: writes fail | `evict` | in place |
| `commands` | contract level | `"7.2"` | in place. Only goes up |
| `shards` | 1, or 3 and more for cluster mode | 1 | 1 to many: starts empty. Many to more: online |
| `tls` | `required` or `off`, for imported programs that cannot do TLS | `required` | in place, connections drop |
| `provider` | typed cloud settings | – | depends on the field |

- `whenFull` is always sent explicitly, because defaults differ: Valkey refuses writes, the Terraform provider for Azure evicts only keys with an expiry.
- There is no engine version field. Engines move with the class, because security fixes cannot wait for every owner.

## 5. Classes

`maxDataLoss` is `all` and `restoreWindow` is none everywhere. `survives` is about the service, not the content. The downtimes are our promises, derived from the linked documentation; no cloud guarantees them.

| | `dev` | `production`, own nodes | AWS | Google | Azure |
|---|---|---|---|---|---|
| Implementation | 1 Valkey | 2 Valkey, 3 Sentinel | ElastiCache for Valkey, 2 nodes, cluster mode off | Memorystore for Valkey, 1 replica, cluster mode off | Managed Redis, non-clustered, high availability on |
| `survives` | `nothing` | `machine`; `zone` with 3 zones | `zone` | `zone` | `zone` where the region has zones |
| `maxDowntime` | – | 30 s | 60 s; [a few seconds plus DNS](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/AutoFailover.html) | 120 s; [tens of seconds](https://docs.cloud.google.com/memorystore/docs/valkey/ha-and-replicas) | 60 s; [10 to 15 s](https://learn.microsoft.com/en-us/azure/redis/failover) |
| After losing the primary, usually | empty | content kept, last writes lost | same | same | same |
| Footprint | 15 MiB idle *(est.)* | 80 MiB idle in total *(est.)*; loaded 2 × 1.5 × `memory` | node size from `memory` plus AWS's 25% reserve | at least [1.08 GB](https://docs.cloud.google.com/memorystore/docs/valkey/instance-node-specification) | 0.5 to [25 GB](https://learn.microsoft.com/en-us/azure/redis/architecture), about 20% reserved |

- An idle Valkey takes about [3 MB](https://valkey.io/topics/faq/); the rest is our supervisor, Sentinel and TLS.
- **Not ElastiCache Serverless:** it [only speaks cluster mode](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/WhatIs.deployment.html).
- **No built-in per-node cache for `dev`.** It would save a few MiB, but behave differently from Valkey, or let one program flush another's data.

## 6. How it works on our own nodes

**Engine: Valkey 9.2.** BSD-3, Linux Foundation, three years of fixes per minor version. On 2026-12-09 it released security fixes for six branches on one day.
- **Dragonfly** left the Business Source License for its own [source-available one](https://github.com/dragonflydb/dragonfly/blob/main/LICENSE.md) with v2.1: at most 100 production vCPUs, and not offered as a standalone cache. Unusable for us.
- **Garnet** is MIT and active, but a separate engine in C#. It is the fallback if Valkey fails.
- **KeyDB** is BSD, with no release since October 2023.

**Layout.** One primary and one replica on different machines, and three Sentinels on three machines. Sentinel is Valkey's own failover monitor, from the same program. Three machines are the minimum; with two the plan fails. Valkey's built-in cluster election is no alternative: it needs a majority of primaries, so a single shard can never fail over.

**Sentinel decides, our supervisor guards.** Failover does not need the control plane. But Sentinel was not made for programs that are restarted automatically, so a small Rust supervisor in each copy adds five rules:
1. **A restarted Valkey never comes back as primary by itself.** It stays closed until Sentinel has promoted the other copy, then joins as its replica. It starts empty as primary only if no other copy holds data.
2. **A replica cannot be promoted before its first full copy is complete** (`replica-priority 0` until then). Only then does it count as ready.
3. **At a cold start of all copies, copy 0 becomes primary,** and only after two of three supervisors agree that nobody knows a primary.
4. **Identity is a name, not an IP.** Each copy announces its stable name. Replication uses TLS and a password of this cache only, so a reused address cannot join two caches. Each Sentinel keeps a fixed ID: Sentinels never forget each other, so every new ID would raise the majority they need.
5. **A busy Valkey is not restarted.** A restart empties it. If it does not answer for 10 s, Sentinel fails over.

**The address** always leads to the copy that is primary. Nodes check the role themselves. Sentinel closes old client connections when it demotes a copy. Failover takes about 15 s *(est.)*. There is no address for reading from replicas.

**Memory.**
- `memory` becomes Valkey's `maxmemory`. The container gets 1.5 × `memory` + 64 MiB *(est.)*, as request and limit, for fragmentation, client buffers and full copies to a replica.
- With `fork()`, a full copy under heavy writes can need [2×](https://valkey.io/topics/forkless/). Valkey 9.2 can copy without it, and we switch that on. The feature is one month old, and 9.2.1 and 9.2.2 fixed crashes in it, so it must pass our fault tests first. Until then the factor is 2.
- No snapshots or append-only files are written.

**Security.**
- TLS 1.2 or newer, and one user per consumer; the default user is off. On Azure all consumers share one key behind the scenes.
- Valkey does not replicate users, so the supervisor writes them to every copy and compares the result (`ACL DIGEST`).
- Cost: [lower throughput](https://valkey.io/topics/tls/), perhaps 10–30% with small values *(est.)*, and expensive new connections.

## 7. Operations

Nothing here loses data by our rules, so nothing needs a signature. The last column says what happens to the content.

| Operation | Day | Effect | Content |
|---|---|---|---|
| `connect` | 1 | opens a session, recorded | – |
| `resize` | 2 | changes the spec | kept; shrinking evicts |
| `restart`, engine upgrade, node drain | 2 | acts: replica first, then an orderly handover (`SENTINEL FAILOVER … COORDINATED`), then the old primary | usually kept. `dev`: emptied |
| `failover` | 2 | acts | last writes may be lost. AWS allows 15 a day and calls it a test |
| `rotate` | 2 | acts: old and new password both work until every consumer has rolled out | kept |
| `flush` | 2 | acts | **emptied**. Also the drill for an empty start |
| `inspect` | 2 | status only: hot keys, big keys, slow commands, keys without expiry, hit rate | kept |
| swap class, `shards` 1 to many | 3 | changes the spec | **starts empty** |
| raise `commands` | 3 | changes the spec | kept |
| delete | 3 | changes the spec; refused while something `uses` it | gone |

- Engine upgrades run in the namespace's maintenance window. Going back may mean starting empty, because older versions cannot read newer snapshots.
- `KEYS` stays allowed, because common libraries use it, but `inspect` reports it. One call blocks everybody.

## 8. Swapping the class

**It starts empty.** We do not offer a copy: the snapshot formats of Valkey 9 and newer Redis have diverged (`src/rdb.h` marks Redis's versions as foreign).

1. Create the new cache.
2. At the chosen time, switch the address and close old connections. Programs keep their password.
3. Flush the old one. Going back therefore also starts empty, and never serves outdated values.
4. Delete the old one after a day.

**Protecting the database behind an empty cache is the application's job,** because only the application knows how to compute a value once and reuse it. It needs: one request per missing key at a time, expiry times with some randomness, and a limit on concurrent database queries. What we do:
- The plan shows the current hits per second. That is the extra load to expect.
- **Two caches of the same consumer are never emptied at once.** The second waits until the first one's hit rate has recovered, or a person continues.

## 9. When things fail

| Failure | What happens | Lost |
|---|---|---|
| Primary process or machine | Sentinel promotes the replica | writes not yet copied, normally well under a second |
| Replica | nothing. A new copy follows when the control plane can place one | – |
| Both copies | comes back empty, without a person | everything |
| Network split | **both sides may accept writes until it heals.** We prefer availability; this is why locks here are not safe | all writes on the isolated side |
| Memory full | evicts, or refuses writes | evicted keys |
| Control plane or Git down | serving and failover continue; resize and rotation wait | – |
| Whole cache gone | programs must still start: `uses` on a `Cache` never holds back a start | – |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Account balances lived in Redis. The overloaded primary was restarted with a wrong configuration, lost all balances, and customers were charged repeatedly | [Twilio, 2013](https://www.twilio.com/en-us/blog/company/communications/billing-incident-post-mortem-breakdown-analysis-and-root-cause-html) | No durable grade; `looksLikeDatabase`; a primary is never simply restarted |
| A rebooted primary comes back empty, and its replicas copy the emptiness. Also true for a customer's reboot on ElastiCache | [Valkey](https://valkey.io/topics/replication/), [AWS](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/AutoFailover.html) | Rule 1. On AWS, `restart` is a failover, not a reboot |
| **Kubernetes:** going from one to two copies and changing memory together. Readiness was only a ping, so the operator restarted the one full copy, and Sentinel promoted the empty one | [Palark, Spotahome operator](https://palark.com/blog/failure-with-redis-operator-and-redis-data-analysis-tools/) | Rule 2; one change at a time |
| **Kubernetes:** after a power cut all pods started together, and each declared itself primary. It did not heal. Closed as "not planned" | [Bitnami #17047](https://github.com/bitnami/charts/issues/17047) | Rule 3 |
| **Kubernetes:** cluster nodes kept announcing the IP of a pod that was gone. Open since 2017 | [redis #4289](https://github.com/redis/redis/issues/4289) | Rule 4; `shards` comes later |
| **Kubernetes:** from outside, a busy node looks like a hung one, so the liveness check restarts it | [valkey-operator docs](https://github.com/valkey-io/valkey-operator/blob/main/docs/valkeycluster.md) | Rule 5 |
| An agent rollout caused cache nodes to be replaced by empty ones. Database load grew faster than the miss rate, queries timed out, and the caches could not refill until Slack held users back | [Slack, 2022](https://slack.engineering/slacks-incident-on-2-22-22/) | One emptying at a time, waiting for the hit rate |
| Restoring large caches from nothing failed at first. Players were let back in 10% steps | [Roblox, 2021](https://about.roblox.com/newsroom/2022/01/roblox-return-to-service-10-28-10-31-2021) | Starting from nothing is a release test; `Route` must be able to limit admission |
| One request per missing key cut peak database load from 17,000 to 1,300 queries a second | [Facebook, 2013](https://www.usenix.org/system/files/conference/nsdi13/nsdi13-final170_update.pdf) | Named as the first thing the application must do |
| After a power cut, programs could not start because Redis was down | [GitHub, 2016](https://blog.github.com/news-insights/company-news/january-28th-incident-report/) | A cache never holds back a start |
| AWS reserves 25% and warns that a forked copy can double memory use | [AWS](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/redis-memory-management.html) | `memory` means data; we add the reserve |
| Azure retires Azure Cache for Redis by tier on 2027-03-31 and 2028-09-30. Programs must change host name and key | [Azure](https://learn.microsoft.com/en-us/azure/azure-cache-for-redis/retirement-faq) | Our own address and credentials |
| AWS charges extra for Redis 4 and 5 since February 2026 and will move what is left to Valkey after January 2029 | [AWS](https://docs.aws.amazon.com/AmazonElastiCache/latest/dg/extended-support.html) | Users pin the command level, never the engine |
| In a partition test, 56% of acknowledged writes were lost. An old version, but the replication is still asynchronous | [Jepsen, 2013](https://aphyr.com/posts/283-jepsen-redis) | The network split row in section 9 |

I found no first-hand report from a named company about an outage caused by `KEYS`, only guides.

## 11. Prior art read

| Source | We take | We do differently |
|---|---|---|
| valkey `c949477343c6` (tag 9.2.2): `src/sentinel.c`, `src/cluster_legacy.c:6468`, `src/rdb.h`, `src/commands/*.json`, `valkey.conf`, `00-RELEASENOTES` | Sentinel, orderly handover, the command list | The five rules |
| valkey-doc `e7ffe74fc67f`: `replication.md`, `sentinel.md`, `forkless.md`, `acl.md` | The warnings about empty primaries and two Sentinels | – |
| valkey-operator `c95c3f3fc9ed`: `docs/valkeycluster.md` (Apache-2.0, first release candidate on 2026-12-16) | Hold a crashed primary until a replica has taken over; count a copy as ready only after its first sync | It runs cluster mode only. With one shard its operator must do the takeover; ours needs no controller |
| kubeblocks `d6364081f4e0`: `apis/apps/v1/componentdefinition_types.go` (AGPL-3.0, read for ideas only) | Role check and handover as declared actions | The role check runs on the node, not through an operator |
| tf-aws `2e4ba701d503`: `elasticache/engine_version.go` | Redis to Valkey in place | It recreates the cache on a downgrade. We stop and say `STARTS EMPTY` |
| tf-azurerm `0c50f4d4a0b4`: `managed_redis/r_update.go` | – | A changed clustering policy, module or replication group **deletes and recreates the database inside an update**. Our plan must show that |
| tf-google `e0751db135cc`: `resource_memorystore_instance.go` | – | Mode and encryption are fixed at creation, so both start empty |

## 12. Hardest problems and cost

1. **People will still use it as a database.** Detection sees patterns, not intent.
2. **The border between Sentinel and our supervisor.** Two programs react to the same failure. Sentinel cannot run in our deterministic simulator, so this needs fault tests with real processes.
3. **Sentinel itself is a target.** Until 9.2.2, a client allowed to publish could redirect monitoring or learn the primary's password (CVE-2026-125944). Fast engine upgrades are a requirement.
4. **Certificate names in clouds.** A cloud's certificate carries the cloud's host name, so a program that checks it against our name fails (section 13).
5. **Cost:** production takes three times `memory` in RAM, four times until copying without `fork()` is trusted. Four implementations must pass the same conformance tests for every release.

## 13. Needs from others

- **`Service` / `StatefulService`:** an address that follows a role. Nodes check the role and switch within 2 s, without the control plane. `Postgres` needs the same.
- **`StatefulService`:** stable names without volumes, a hook before a copy is stopped, and a way for the supervisor to delay a start.
- **`Pod`:** `uses` on a `Cache` must not hold back start or readiness. Memory limits that change in place. A `cluster: true` flag on `uses`.
- **One shared answer for connections to managed services.** I suggest a relay on each node: it shows our certificate to the program, checks the cloud's, and replaces our password where the cloud dictates its own, as Azure's access keys do. It must never share a connection between clients. It does not work with `shards` above 1, because cluster nodes announce their own names.
- **`Domain`:** a certificate for the internal name, renewed without a restart.
- **`Secret`:** two valid versions during a rotation, and a signal when all consumers have moved.
- **`Route`:** admit a limited share of traffic, raised in steps.
- **Core:** hold a step for a person's confirmation, with a reason and without a signature.

## 14. Open questions

1. **Should durable Redis become its own resource?** Not now. Look again when open-source Valkey ships synchronous replication and a second cloud offers it.
2. **Should version 1 include `shards`?** No. Keep the field and let every class refuse values above 1. Several caches by purpose cover most needs, and cluster mode brings a second failover system and visible node names.
3. **Sentinel, or an election library shared with `Postgres`?** Sentinel now. If `Postgres` builds its own, move over: one mechanism, testable in the simulator.
4. **Is a confirmation enough to empty a cache that looks like a database?** Yes. A signature would admit that it is one.
5. **The README needs two additions:** `all` as a value of `maxDataLoss`, and a sentence that `survives` is about the service, not the content. I recommend both.
