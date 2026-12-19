# Postgres

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

`Postgres` is **one logical database**: what a connection string points to, with its owner role, backups and credentials.

The class decides where it lives:
- **dev:** many databases share one server. Cheap, and there can be many.
- **production:** every database gets its own server with three copies. Restores, parameters, preloaded extensions, transaction ID age and major upgrades all belong to a *server*, so sharing one ties strangers together.

**It is not:**
- superuser access, which the clouds do not give either.
- a manager of your tables. Schema migrations belong to the application (section 6).
- for databases that only speak the protocol. Aurora DSQL has no temporary tables ([notes](../research/abstraction_patterns.md)), so it is not an implementation.

## 2. Contract

- Postgres protocol 3, TLS with `verify-full`, SCRAM passwords.
- `version` is the major version. Minor versions come with the class.
- Default `"18"`. Version 19.0 is [one month old](https://www.postgresql.org/docs/19/release-19.html), [not on RDS yet](https://docs.aws.amazon.com/AmazonRDS/latest/PostgreSQLReleaseNotes/postgresql-release-calendar.html) and [a preview on Azure](https://learn.microsoft.com/en-us/azure/postgresql/configure-maintain/concepts-version-policy). A major version becomes the default once all three clouds and our backup tool support it.
- New databases start at 17 or later. Older ones can be adopted or migrated from.

## 3. Example

```yaml
kind: Postgres
name: orders
spec:
  requires: {survives: machine, restoreWindow: 14d}
  compute: {cpu: 2, memory: 8Gi}
  extensions: [pg_trgm, vector]
  backup: {to: Bucket/backups}        # usually set by the namespace's default class
---
kind: Service
name: checkout
spec:
  uses:
    - {ref: Postgres/orders, as: DB}  # DB_HOST, DB_URI, … as the role `app`
---
kind: Job
name: orders-migrate                  # runs before the rollout of checkout
spec:
  uses:
    - {ref: Postgres/orders, as: DB, access: owner}
```

In `dev`, `kind`, `name` and an empty `spec` are enough.

## 4. Fields

**Portable: same meaning in every class**

| Field | Meaning, default | A change |
|---|---|---|
| `version` | major version, `"18"` | **migrates** (section 8) |
| `compute` | least CPU and memory; the size actually given is in status | restarts copy by copy, seconds of interruption |
| `extensions` | list, checked against what the class offers | in place; some need a restart. Removing an entry never drops the extension |
| `parameters` | typed per major version, generated from `pg_settings`. Unknown ones are refused, and so are those we own (`wal_level`, `synchronous_standby_names`, `archive_command`) | in place or restart, shown in the plan |
| `locale` | `C.UTF-8` from Postgres itself | **migrates** |
| `access` | who may use it as `app`, `reader` or `owner`. Same namespace: `app` and `reader`; `owner` must be listed | in place |
| `backup` | `to`, `window` (14 d), `testEvery` (7 d) | in place; a shorter window needs a signature |
| `deletion` | `protect: true`, `finalBackup: true`, enforced by us and not only by the cloud's flag | in place; switching off needs a signature |
| `maintenance` | weekly window for minor versions | in place |

**Extended: not offered by every class**

| Field | Meaning, default |
|---|---|
| `readers` | extra read-only copies with their own address, 0. They lag, and may show commits [in another order than the writer](https://jepsen.io/analyses/amazon-rds-for-postgresql-17.4) |
| `pooling` | `none` or `transaction`. Default `none`, because transaction pooling breaks `LISTEN`, `SET` and session locks ([PgBouncer](https://www.pgbouncer.org/features.html)) |
| `maxStorage` | limit for automatic growth |

**In `provider`:** volume sizes, WAL volume, Aurora capacity units, storage type. Storage size is not portable: four of the nine services we compared have none ([notes](../research/abstraction_patterns.md)).

**Not a field:** "restore from". A restore is an operation. Left in the spec, it could run twice.

## 5. Classes

| | dev | production, own nodes | AWS | Google | Azure |
|---|---|---|---|---|---|
| Implementation | shared server per namespace and major version | 3 copies on 3 machines, Patroni, etcd | RDS Multi-AZ; Aurora in `provider` | Cloud SQL, regional | Flexible Server, zone-redundant |
| `survives` | process | machine; zone if the copies span three zones | zone | zone | zone |
| `maxDataLoss` | unbounded | 0, exact terms in section 6 | 0 | 0 | 0 |
| `maxDowntime` | – | 60 s *(estimate)* | 120 s; Aurora 60 s (both "typical") | 60 s ("typical") | 120 s, [longer under load](https://learn.microsoft.com/en-us/azure/postgresql/high-availability/concepts-high-availability) |
| `restoreWindow` | none | 14 d, any length you pay for | up to 35 d | 7 d, or 35 d on Enterprise Plus | 7–35 d |
| Idle footprint *(estimate)* | 50 MiB per server, 8 MiB disk per database | 150–250 MiB and 1–2% of a core per copy, three times the disk | the cloud's, plus the front | same | same |

Cloud values without a link are sourced in the [notes](../research/abstraction_patterns.md), Q3.

- **dev** gives a database its own server when it sets server-wide parameters or preloaded extensions.
- **No asynchronous production class.** Section 10 shows what it loses.
- **Region:** no class promises it. A follower elsewhere, promoted by a person, can come later.
- **Cloud classes have a front:** two PgBouncer copies in session mode, which [keeps all Postgres features](https://www.pgbouncer.org/features.html). RDS puts [its own endpoint name into the certificate](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL.Concepts.General.SSL.html), so `verify-full` fails for our address without one. Cost: one more hop and one more program to patch.
- **Cloud maintenance is not ours to promise.** Cloud SQL's [mandatory maintenance of December 2026](https://docs.cloud.google.com/sql/docs/mandatory-maintenance) ignores deny periods. Status shows announced dates.
- **End of support:** switching off AWS Extended Support makes RDS [upgrade the major version by itself, possibly at once](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/extended-support-charges.html). We leave it on, show the date and the charge a year ahead, and propose a migration.

## 6. How it works on our own nodes

### Who is primary

Each database has **three copies, each with Postgres, [Patroni](https://github.com/patroni/patroni), an etcd member and our copy agent (Rust)**. Patroni elects the primary through these three etcd members. Our control plane takes no part, so failover works while it is down.

- **Why Patroni:** it has handled these cases for years. The parts we need are about 21,000 lines (our count). Our own version would meet the same bugs again.
- **Why etcd beside each copy:** voters and data copies are the same machines, so a side that can elect also has the data. A shared etcd would be one failure for all databases.
- **If etcd loses its majority,** Patroni's failsafe mode keeps the primary running as long as *every* other copy answers it.
- **Cost:** Python in the image and two more engines to patch.
- The copy agent hides Patroni behind a small interface, so it can be replaced.

Settings: `synchronous_mode: quorum`, `synchronous_node_count: 1`, `synchronous_mode_strict: true`, `failsafe_mode: true`, `check_timeline: true`, `ttl: 30`, `loop_wait: 10`, `retry_timeout: 10`, `primary_start_timeout: 30` (default 300; waiting longer gains nothing when a second machine has every commit).

### The exact promise

**A commit that was confirmed is on disk on two machines. Losing any one machine loses no confirmed commit.** Exceptions, all part of Postgres:
- A session that sets `synchronous_commit` to `off` or `local` gives up the promise for itself.
- A commit cancelled while waiting is stored locally but maybe nowhere else. Postgres only warns.
- If the connection breaks during commit, the outcome is unknown.
- Unlogged tables are empty after a failover.

If all copies are lost, we restore from backup. The loss is up to about 60–90 s *(estimate: `archive_timeout` of 60 s plus upload)*.

If both standbys are gone, **writes wait**. `allow-solo` lets them continue on one machine for a limited time, with a signature.

### Stopping the old primary

1. **It cannot confirm writes** without a second machine. This is the real protection.
2. **Patroni demotes it** before its lock expires at 30 s.
3. **The node agent kills the copy** if the copy agent has not shown a fresh lock, or active failsafe mode, for 25 s. This covers a hung Patroni whose Postgres still streams to a standby. Patroni's own answer is a [watchdog device](https://github.com/patroni/patroni/blob/01b6fb8a7e9ff19c5a128fb0137bd86eada1d399/docs/watchdog.rst), but that resets the whole machine with everyone else's work on it.
4. **The address follows the role.** Nodes with clients ask the three copies directly who leads, and cut old connections when it changes.

For [`StatefulService`](stateful-service.md): Postgres needs **no** outside proof before promoting, because writes need two machines. Its role number is the Postgres timeline.

A copy that returns with extra, never confirmed WAL is rewound with `pg_rewind` or rebuilt. Its old files are kept for 7 days.

### Disks

**Local disks; Postgres does the copying.** Replicated volumes below a replicated database write everything several times, and a failover would still need crash recovery. WAL has its own volume. Cost: after losing a machine a copy must be rebuilt, from the `Bucket` and not from the busy primary.

- **A full disk is not a failed machine.** No failover. At 85% we grow the volume or warn, and at 95% the database becomes read-only for `app` *(thresholds: estimate)*.
- Every replication slot has an owner and a size limit. Past it, the slot is dropped, not the database.

### Backups

**pgBackRest** writes WAL continuously and a full backup weekly with daily differences, encrypted before upload.

- The plan refuses a `Bucket` that depends on this database, its cell, or any key stored only there.
- The database can add backups but not delete them. The bucket keeps versions.
- If archiving falls behind, we alarm and keep WAL. We never set `archive-push-queue-max`, which reports WAL as archived, drops it and ends the restore window there ([documentation](https://pgbackrest.org/configuration.html)).
- **A restore test runs every week:** restore to a random moment on a temporary server, check with `pg_amcheck`, read every row, record the time. If none succeeded for 14 days, the class reports its `restoreWindow` as **broken**, and `requires` fails in the next plan.

### Roles and credentials

| Role | Can log in | May |
|---|---|---|
| `<db>_owner` | no | own everything, change the schema |
| `app`, `reader` | no | read and write; read. Default privileges cover new tables |
| two logins per consumer, `…_a` and `…_b` | yes | what its role may |

Rotation changes the idle login, delivers it, waits until the old one has no sessions, and only then blocks it. Both work meanwhile ([AWS calls this alternating users](https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotation-strategy.html)). We send only SCRAM verifiers to Postgres, never clear text.

Cloud token logins are `provider` settings, not the default: RDS tokens last 15 minutes, so every program would have to fetch them.

**Schema migrations are the application's**, as a `Job` with the role `owner` and a default `lock_timeout` of 5 s. kermanich creates only the database, roles and extensions.

### A vanished database is never recreated empty

- Status remembers the Postgres system identifier from the first start.
- `initdb` runs once: only if status, etcd *and* the backup repository have no history.
- An empty volume can only become a standby. A wrong identifier stops the copy.
- All copies gone means state `Missing`: stop, alarm, offer a restore. Starting empty needs a signature.
- Removing the object from Git, or the app that contains it, only marks it as orphaned.

## 7. Operations

| Day | Operation | Effect | Interruption | Can lose data |
|---|---|---|---|---|
| 1 | create | spec | – | no |
| 1 | adopt an existing server | status | none | no |
| 1 | `restore at=<moment>`, `clone` | **new database**, proposes a cutover | none | no; the cutover drops later writes, signature |
| 2 | scale, change parameters | spec | seconds | no |
| 2 | minor version | class channel, in the window | seconds | no |
| 2 | switch over, restart | status | seconds | no |
| 2 | back up now, test a restore | status | none | no |
| 2 | rotate credentials | status | none | no |
| 2 | open `psql` | session, recorded | none | as the role allows |
| 3 | major version, locale, class, region | **new database**, cutover | 5–60 s of writes *(estimate)* | no, checked (section 8) |
| 3 | `complete`, `reverse` a migration | status | none; as above | `complete` removes the old database: signature |
| 3 | rebuild a copy | status | none | no; a copy that is still in sync only if the other two are healthy |
| 3 | vacuum, reindex, repack a table | status | short lock | no |
| 3 | freeze the schema | expiring claim | no DDL | no |
| 3 | `allow-solo` | expiring claim | none | **yes, signature** |
| 3 | force a failover without majority | status | seconds | **yes, signature** |
| 3 | drop an extension, delete backups, shorten the window | spec | – | **yes, signature** |
| 3 | delete | final backup first; name blocked | final | **yes, signature** |

**Minor versions** go to standbys first, then switch over. They spend a week in `dev` before production and can go back to the previous build. Connections return with random delays.

**What we watch and act on:**

| Danger | Action |
|---|---|
| Transaction ID wraparound | Postgres starts by itself at an age of 200 million. We warn at 500 million, add workers at 1 billion and page a person at 1.5 billion (limit about 2.1 billion; our thresholds are estimates) |
| What blocks vacuum | name the old transaction, slot or prepared transaction in the alarm |
| Connections run out | limit per login, 5 reserved for us, idle transactions end after 5 min |
| Bloat | report; `repack` is an operation. Version 19 has `REPACK CONCURRENTLY` |
| Sort order of a new OS library | see `locale`; copies refuse to start on another library version if an index depends on it |

## 8. Swapping the class

| Change | How |
|---|---|
| dev → anything | starts empty, or a copy on request |
| own nodes ↔ RDS, Aurora, Cloud SQL, Azure | planned migration |
| new major version, locale or region | the same planned migration |
| own nodes → own nodes, large database | a standby becomes the new server: `pg_createsubscriber`, `pg_upgrade`, catch up. No first copy over the network |

**One procedure for all of them,** built on logical replication. Each step is recorded and can be repeated:

1. **Check:** tables without a key, large objects, extensions, locale and version on the target, disk space for WAL during the copy, network in both directions. The plan lists every blocker. RDS needs `rds.logical_replication`, a [reboot](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/PostgreSQL.Concepts.General.FeatureSupport.LogicalReplication.html) if not set. We set it when we create one.
2. **Create** the target with the same logins and passwords. Freeze the schema.
3. **Copy, catch up, `ANALYZE`.**
4. **Compare** every table in chunks: row count and checksum.
5. **Pause writes:** hold new connections, end old ones. Wait until the target has the last position. Copy sequences with a reserve. Recheck chunks that differed.
6. **Switch the address** and start replication **backwards** before the target takes the first write.
7. **Way back:** `reverse` works the same way for 7 days. The first DDL on the new side ends it, after a warning. Then `complete`. After that, going back is a new migration.

If step 5 takes longer than 60 s, we let the old database continue and report why.

**Who checks that nothing was lost?** The migration controller, in steps 4 and 5. It refuses to switch on any difference and stores the result.

| [Not copied](https://www.postgresql.org/docs/current/logical-replication-restrictions.html) | What we do |
|---|---|
| DDL | frozen during the migration |
| Sequences (before version 19) | copied in the pause, plus a reserve |
| Large objects | blocker: offline dump and restore, downtime shown |
| Tables without a key | full row identity if small, otherwise a blocker |
| Roles, grants, extensions | created by us on the target |
| Unlogged tables, materialized views | listed; views are refreshed |
| Restore history | the old backups stay for the full window; the new one starts with a base backup before the switch |

## 9. When things fail

| Failure | What happens |
|---|---|
| Control plane, Git or registry down | nothing changes; failover still works |
| Primary's machine dies | 30–60 s without writes *(estimate)*, no confirmed commit lost |
| One standby dies | nothing; it is rebuilt |
| Both standbys die | reads work, writes wait |
| Primary cut off | it stops confirming at once and stops by 30 s; the others elect |
| etcd majority lost, network fine | the primary continues in failsafe mode, no failover possible |
| All three copies cut off from each other | no writes anywhere |
| Backup bucket down | database runs, WAL collects locally, alarm with the time left |
| Cloud failover | after it we ask which instance accepts writes, and do not trust the event |
| Monitoring silent | state `Unknown`, never healthy |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| CloudNativePG 1.30.0 with default asynchronous replication: a partition left two primaries confirming writes for 99 s. Of 1,472 confirmed writes 291 vanished and 562 were overwritten. With quorum commit none were lost. ClickHouse adds: promoting another copy does not stop the old one, and cancelled or `local` commits still land | [Coroot](https://coroot.com/blog/reproducing-split-brain-on-cloudnativepg/), [issue 11280](https://github.com/cloudnative-pg/cloudnative-pg/issues/11280), [ClickHouse](https://clickhouse.com/blog/fencing-a-postgres-primary-that-might-still-be-alive) | strict quorum commit is the only production mode; the node kills by deadline; exceptions are part of the promise |
| Fly.io twice. Patroni coordinated through an overloaded Kubernetes API: databases dropped out. A shared etcd failed later: failsafe mode kept all existing databases up | [first](https://fly.io/infra-log/postgres-control-plane-outage/), [second](https://fly.io/infra-log/patroni-etcd-storm) | etcd per database, failsafe mode on, no Kubernetes-style API in the failover path |
| Datadog's zone-failure exercise: Patroni refused to promote lagging asynchronous copies. They moved to strict synchronous mode, at 23–34% less throughput in `pgbench` and no visible effect in applications. They rejected replicated disks | [Datadog](https://www.datadoghq.com/blog/engineering/postgresql-ha-kubernetes) | same mode, local disks; the cost is stated in section 12 |
| An Aurora failover went back twice. Both instances took writes briefly, storage refused, both crashed. AWS confirmed it | [Hightouch](https://hightouch.com/blog/uncovering-a-race-condition-in-aurora-rds) | pause writers before a planned cloud failover; check the writer afterwards |
| GitLab lost about 6 h of data: dumps failed silently, the bucket was empty, alarm mails were rejected | [GitLab 2017](https://about.gitlab.com/blog/postmortem-of-database-outage-of-january-31/) | weekly restore test; an untested window counts as broken |
| GitHub: 43 s of partition promoted databases across the continent, then 24 h of repair | [GitHub 2018](https://github.blog/news-insights/company-news/oct21-post-incident-analysis/) | never an automatic failover between regions |
| Wikimedia: removing an app with `helmfile destroy` removed its database cluster too. Restored from backup | [T391087](https://phabricator.wikimedia.org/T391087) | removal only orphans; deletion is a signed operation |
| Wraparound stopped Sentry, and Mandrill for about 40 h. The warnings had drowned | [Sentry](https://blog.sentry.io/transaction-id-wraparound-in-postgres), [Mailchimp](https://mailchimp.com/what-we-learned-from-the-recent-mandrill-outage/) | we act ourselves, then page a person early, naming the blocker |
| A cloud's automatic minor upgrade changed connection behaviour, pools reconnected in step, and the provider refused to go back | [Clerk 2025](https://clerk.com/blog/2025-09-18-database-incident-postmortem) | minor versions staged, with a way back; random reconnect delays |
| A full WAL disk looked like a dead primary and caused a useless failover. RDS storage growth is limited to 4 changes in 24 h and cannot prevent a full disk | [CNPG 4521](https://github.com/cloudnative-pg/cloudnative-pg/issues/4521), [RDS](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_PIOPS.Autoscaling.html) | no failover on a full disk; early read-only mode; bounded slots |
| RDS blue/green: any DDL degrades it and you start over, restore history is not carried over, no way back after the switch | [limits](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/blue-green-deployments-considerations.html), [switching](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/blue-green-deployments-switching.html) | our own migration with a frozen schema, comparison and reverse replication |
| glibc 2.28 changed sort order: indexes miss rows, uniqueness breaks, and a standby on the newer system is silently wrong | [Postgres wiki](https://wiki.postgresql.org/wiki/Locale_data_changes) | built-in `C.UTF-8`; an OS change counts as a migration |

## 11. Prior art read

| Project, commit | Files | We take | We do differently |
|---|---|---|---|
| Patroni `01b6fb8a` | `docs/dcs_failsafe_mode.rst`, `replication_modes.rst`, `watchdog.rst`, `patroni/ha.py` (1468, 2662–2687), `quorum.py`, `api.py` | all of it, as a program | etcd beside each copy; our node agent instead of the watchdog |
| CloudNativePG `3658afdc` | `docs/src/failover.md`, `instance_manager.md`, `failure_modes.md`, `postgres_upgrades.md`, `storage.md`, `recovery.md:645`, release notes 1.30 and 1.31 | local disks, refusing a non-empty archive, `CONNECT` revoked from `PUBLIC`, fast shutdown | its failover needs the operator and the Kubernetes API, 40–55 s after a node loss. Ours needs neither |
| KubeBlocks `d6364081` (AGPL, read only) | `apis/operations/v1alpha1/type.go:79-91` | the list of operations | each one declares data loss |
| AWS provider `2e4ba701` (MPL-2.0) | `internal/service/rds/instance.go:2512-2545`, `blue_green.go` | API order and waiting rules | it switches off deletion protection during a delete. We never do |
| Vitess documentation | [MoveTables](https://vitess.io/docs/reference/vreplication/movetables/), [VDiff](https://vitess.io/docs/reference/vreplication/vdiff/) | reverse replication, comparison before the switch, `complete` as its own step | applied to logical replication |
| GitLab, Gadget | [upgrade talk](https://postgresconf.org/system/events/document/000/002/180/2024-04-postgresconf-PostgreSQL-Zero-Downtime-Postgres-Upgrades-at-GitLab.pdf), [post](https://gadget.dev/blog/zero-downtime-postgres-upgrades-using-logical-replication) | convert a standby, pause in the pooler, sequence reserve | reverse replication always on |

**Engines we ship**

| Engine | Licence | Health |
|---|---|---|
| PostgreSQL | PostgreSQL | strong |
| Patroni 5.0.0 | MIT | active, released 2026-12-16 |
| etcd | Apache-2.0 | strong |
| [pgBackRest](https://pgbackrest.org/release.html) 2.60.1 | MIT | active but fragile: its only maintainer lost their sponsor in April 2026, and [several companies revived it in May](https://www.percona.com/blog/keeping-pgbackrest-open-healthy-and-community-driven/). Fallback: [WAL-G](https://github.com/wal-g/wal-g), Apache-2.0 if built without its GPL part |
| PgBouncer 1.26.2 | ISC | active; that release fixed ten CVEs. On our own nodes it runs only with `pooling: transaction` |

Barman is healthy but GPL-3. [Multigres](https://supabase.com/blog/multigres-private-alpha) (Apache-2.0, built-in consensus) says itself that it is not for production.

## 12. Hardest problems and cost

1. **Proving failover.** A simple partition test found the split brain in a mature operator. Every release needs that test, plus hung processes and full disks. This is most of the work.
2. **Migration to and from clouds:** schema freeze, comparison at scale and the way back.
3. **Write latency:** every commit waits for a second machine.
4. **Three times the disk and up to 0.75 GiB of idle memory per database** *(estimate)*. Too much for a hundred tiny production databases.
5. **Five engines to patch.**

Our own code: about 25,000–35,000 lines of Rust *(estimate)*. CloudNativePG has about 112,000 lines of Go without tests (our count).

Not verified: whether the clouds accept the built-in locale. The migration check must ask the target.

## 13. Needs from others

- **`Service`:** a writer address that nodes choose by asking the copies directly, with the control plane down, and that cuts old connections.
- **`Pod` and node agent:** kill a copy when a local check has not passed for N seconds, without the control plane.
- **`StatefulService`:** three machines or zones, `order: owner`, a new number for a rebuilt copy.
- **`Volume`:** local disks, data and WAL as a group, online growth, never a silent empty replacement.
- **`Bucket`:** add-only credentials, versions or locks, and a statement of everything it depends on.
- **`Secret`:** two valid versions at once, and who still uses the old one. Backup keys readable without this cell.
- **`Identity`, `Domain`:** server certificates for our address, renewed without a restart.
- **`Job`:** run before a rollout, stop it on failure.
- **Core:** remember the system identifier after the object is gone, refuse dependency cycles in the plan, signatures, expiring claims.

## 14. Open questions

1. **Patroni and etcd as finished engines, or our own consensus?** Recommended: Patroni. Look again when Multigres is ready for production or Patroni stalls.
2. **Block writes when both standbys are lost?** Recommended: yes. Continuing would break `maxDataLoss: 0` silently. `allow-solo` is the signed exception.
3. **A cheaper production shape?** Either two data copies plus one that stores only WAL, as [Azure does](https://learn.microsoft.com/en-us/azure/postgresql/high-availability/concepts-high-availability), or a shared server for small databases. Recommended: neither in the first version; the WAL copy next.
4. **`C.UTF-8` as the default?** It sorts "Z" before "a". Recommended: yes. Language order can be set per column, and indexes survive every OS upgrade.
5. **The README's split.** Recommended: one shared migration procedure for all data resources, and the node agent as the one who stops a copy by deadline, on a rule set by the engine's controller.
