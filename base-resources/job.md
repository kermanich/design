# Job

**Status:** design, 2026-12-19. Nothing here has been built or tested. Numbers marked *(est.)* are my estimates.

## 1. What it is

A `Job` is the **definition** of a program that runs to an end. A **run** is one execution of it. The definition lives in Git. A run is an event: a small row in the store, never a file in Git and never an object that Git sync compares.

Applying a `Job` starts nothing. Only four things start a run:

| Starter | Example |
|---|---|
| the Job's own `schedule` | nightly report |
| the `run` command, by a person, program or agent with that grant | backfill for one day |
| a workflow step | migration before a rollout |
| a new `runOnce` key in Git | seed data, once per environment |

| You need | Use |
|---|---|
| one program, on a clock or on demand | `Job` |
| that program before or after something else changes | `Job` without a schedule, started by a **workflow step** |
| something kermanich already knows: backup, restart, failover, upgrade | the **operation** of that resource, not a container |
| work items that keep arriving, or many short ones | `Queue` with a `Service` (line below) |
| a program that never ends | `Service`, or `NodeService` on every machine. A Job has no "once on every machine" mode |
| long chains of data jobs, fair sharing between teams | a batch system or pipeline tool. Not in the core |

A Job knows no other Job; order belongs to workflows. A workflow step names a `Job` and never carries its own container, so grants, logs and history exist in one place. The cost is one extra object for a one-off step.

**The line to `Queue`:** use a `Queue` when the average run is **shorter than 10 seconds**, or when one Job starts **more than one run a second** for long. Basis:
- Starting a container from a cached image took 0.84 to 2.3 s in published Kubernetes measurements ([notes](../research/node_runtime.md)). Under about 10 s of work, starting costs 10% or more.
- A single-copy run costs about 4 durable writes *(est.)*. At 1 run a second, 100 such Jobs use 8% of the 5,121 grouped writes a second we measured without replication.
- Clouds are tighter. Fargate launches [20 tasks a second per account and region, 5 in newer regions](https://docs.aws.amazon.com/general/latest/gr/ecs-service.html). Cloud Run allows [180 job starts a minute per project and region](https://docs.cloud.google.com/run/quotas).
- AWS gives the same advice for Batch: [group short tasks into jobs of 3 to 5 minutes](https://docs.aws.amazon.com/batch/latest/userguide/bestpractice1.md).

The API enforces the rate: one start a second per Job, with bursts of 100. A known list of items is one Job with up to 10,000 `copies`.

## 2. Contract

- **OCI image and exit code.** 0 is success, anything else is failure. Stop is SIGTERM, then SIGKILL after the Pod's grace period.
- **Variables for the program:** `JOB_RUN_ID`, `JOB_SCHEDULED_FOR` (RFC 3339 with offset), `JOB_ATTEMPT`, `JOB_INDEX`, `JOB_COUNT`. The first two stay the same across retries, so a program can recognise repeated work.
- **Schedule:** five-field cron plus an IANA time zone name. One minute is the finest step. No `@every`, no `TZ=` inside the string.
- **No result channel.** Output goes to something in `uses`, such as a `Bucket`. Free-form results would put user data into the core's log. The cost: a workflow can branch only on success or failure.

## 3. Example

```yaml
kind: Job
name: nightly-report
spec:
  schedule: {cron: "30 2 * * *", timeZone: Europe/Berlin}
  deadline: 2h
  pod:
    containers:
      main: {image: "registry.example.com/report@sha256:…", command: [report, --yesterday]}
  uses:
    - {ref: Postgres/orders, as: DB}
```

A database migration before every rollout:

```yaml
kind: Job
name: migrate
spec:
  guarantee: neverTwiceAtOnce
  pod: {…}
---
kind: Service
name: shop
spec:
  rollout:
    before: [{run: Job/migrate}]     # field proposed to service.md
```

1. The merge starts a rollout run. Its first step starts `migrate`, in the version from the same commit.
2. Only `succeeded` lets the new version receive traffic. `failed` ends the rollout with the old version untouched. `unknown` asks a person.
3. The run's key is the rollout's ID plus the step, so a crashed workflow finds its run again instead of starting a second one.
4. It runs on every rollout, so it must be repeatable. Old and new version run side by side, so the schema must suit both. Going back does not undo it.

## 4. Fields

**Every field changes in place and applies from the next run.** Nothing is immutable, and a run keeps the definition it started with.

| Field | Meaning | Default |
|---|---|---|
| `pod`, `uses` | containers and what they connect to ([pod.md](pod.md)). The run ends when the main containers end; helper containers are then stopped | required |
| `schedule.cron`, `.timeZone` | when to start | none; `Etc/UTC` |
| `schedule.startWithin` | how late a missed start may still happen | no limit |
| `schedule.spread` | start at a fixed, hash-chosen moment inside this window | 0 |
| `overlap` | a start while a run is active or waiting: `skip`, `allow`, `replace` | `skip` |
| `runOnce` | a key such as `seed-1`. A key never used in this namespace starts one run | none |
| `deadline` | limit for the whole run, including waiting and retries | `1h` |
| `guarantee` | `atLeastOnce`, `neverTwiceAtOnce`, `atMostOnce` (section 6) | `atLeastOnce` |
| `attempts` | tries per copy; a fixed pause of 10 s doubles up to 10 min | 3; 1 for `atMostOnce` |
| `noRetryOn` | exit codes that end the copy at once, such as `[2]` | none |
| `interruptible` | `true`: a drain may stop it and cheap spot machines are allowed. `false`: a drain waits for it, up to the drain's own limit | `false` |
| `copies`, `atOnce`, `maxFailed` | how many in total (to 10,000), how many side by side, how many may fail. Each copy has its own index and its own attempts | 1, 10, 0 |
| `startTogether` | start all copies at the same moment or none | `false` |
| `parameters` | typed inputs with defaults that `run` may set, delivered as variables | none |
| `keepRuns` | finished runs kept in the store, at most 1,000 | 50 |

- **The 1 h deadline is deliberate.** It kills a job that forgot to set it, and the plan always prints it. Without one, a hung run plus `overlap: skip` stops the schedule for ever, silently.
- **`run` cannot change image, command or identity.** Only declared `parameters` can differ, and an empty value is refused.
- The controller writes run rows and status; Git owns everything in the table.

## 5. Classes

No third-party engine is shipped: the core and the node agent do the work.

| Class | Implementation | Promises | Idle footprint |
|---|---|---|---|
| `dev` | one machine | survives `process` | no process, no CPU; about 3 KB per Job and 0.3 KB per kept run *(est.)* |
| `nodes` (production) | our nodes, control plane on 3 machines | survives `machine`, or `zone` if both span three. `maxDowntime` about 1 min *(est.: 30 s to declare a machine lost, see [`node.md`](node.md), then place and start)* | same |
| `aws` | **Batch on Fargate**; Batch multi-node on EC2 for `startTogether` | survives `zone`; with `startTogether` only `machine` | no process; our row |
| `google` | Cloud Run job | survives `zone` | same |
| `azure` | Container Apps job, one execution per copy | survives `zone` only in a zone-redundant environment | same |

`maxDataLoss` is the unfinished work of the attempt. What the program did to other systems is its own affair.

**What maps to what**

| | Own nodes | AWS Batch | Cloud Run | Container Apps |
|---|---|---|---|---|
| Safe start after an unclear answer | run ID is the container's name | no token in `SubmitJob`; unique job name, then `ListJobs` by name | `startExecutionToken` = run ID | no token; find the execution by the run ID in its template |
| Time limit without us | node kills it | per attempt, from 60 s | per attempt, to 168 h | per replica |
| Copies | to 10,000 | array to 10,000 | to 10,000 tasks | no index of its own |
| `startTogether` | yes | yes, EC2 only | plan fails | plan fails |
| Results kept by the cloud | – | at least 7 days | last 1,000 runs | last 100 (stated for scheduled and event jobs) |

- **Batch instead of plain ECS.** `RunTask` has the better retry token, but no time limit, and a stopped task stays visible for only "at least one hour". An outage of ours longer than that would turn results into `unknown`. Batch has a time limit and keeps results for a week, at the price of slower starts. `provider: {aws.ecs: …}` is there for people who need the start within seconds.
- **kermanich fires every schedule and makes every retry**, also for cloud classes. EventBridge Scheduler, Cloud Scheduler and Azure's cron are not used: they treat clock changes differently, Azure only knows UTC, and all may start a run we never recorded. The cost: cloud jobs start late too when our control plane is down.
- The plan rejects what a cloud cannot do, such as `deadline: 10d` on Cloud Run, and warns when a run needs more than the account's quota. The AWS default is 6 Fargate vCPUs per region.

## 6. How it works on our own nodes

**Starting on schedule**
1. The store keeps one timer per Job: the next due time.
2. When it is due, one transaction checks `overlap`, inserts the run under the key *(Job ID, scheduled time)*, and sets the next timer. The key is unique, so a start can be recorded only once.
3. The scheduler places the copies. The node starts each under its run, index and attempt number, and refuses one it has already started.

**Clock changes.** A time that does not exist runs once, right after the gap. A time that occurs twice runs once, the first time. Schedules with `*` or a step in the hour field follow elapsed time. Schedules in the affected hour get a warning in the plan, which also prints the next three starts. Time zone data is a versioned part of the installation.

**Missed starts.** Nobody fires while the control plane is down; losing one of three machines delays starts by seconds. Afterwards each Job gets **at most one** late run, for the latest missed time, if `startWithin` allows it. That time is found by searching backwards from now, so it does not matter how many were missed. After a long outage, late starts are spread over 10 minutes *(est.)*.
- Nodes do not fire schedules themselves. They could not judge `overlap`.
- A new schedule, or the end of a pause, counts from now and never backwards.
- After restoring the control plane from a backup, schedules begin **paused**, with a list of what would start. The restored state does not know the latest runs.
- If the leader's clock is far from the other replicas', it fires nothing and raises an alarm.

**A machine disappears in the middle.** We cannot know whether the program still runs, because nodes keep working without the control plane.

| `guarantee` | What happens | Pays with |
|---|---|---|
| `atLeastOnce` | a new attempt starts once the machine is declared lost | two may run at the same time |
| `neverTwiceAtOnce` | a new attempt waits until the old one is proven over: the node reports, or the machine is cut off | may wait until the deadline |
| `atMostOnce` | no second attempt. The run ends as `unknown` and raises an alarm | a person decides |

- *Exactly once* is not offered. Only the program can achieve it, with `JOB_RUN_ID`.
- **The node enforces the deadline itself**, without the control plane. After the deadline plus grace period, a lost run is over even if nobody can reach the machine. So a lost machine blocks the schedule at most that long. One hole remains: a frozen machine that wakes up runs on for a moment. `Volume` protects single-writer disks.
- **Interruptions are not failures.** A drain, cloud maintenance, missing capacity or a failed image pull uses up no attempt; only the deadline limits them. A *lost machine* is free once per copy. After that it counts, because the program may be what kills the machines.
- After two failures on one machine, the next attempt goes to another.

**Copies.** The store keeps one small row per *running* copy and two bitmaps per run, succeeded and failed: about 2.5 KB for 10,000 copies.

**Starting together** (gang scheduling, for distributed training):
- All copies are placed in one transaction in one cell, or none is. Nothing is held while waiting, so two such Jobs cannot block each other.
- Each copy gets a DNS name. If one fails, all stop and the group uses one attempt. At most 1,000 copies *(est.)*.
- **Out of scope:** waiting lines, priorities, sharing between teams, placement by network distance, different roles in one Job. A large group can wait for ever behind small Jobs; give it its own nodes. Kubernetes leaves this to Kueue and Volcano as well.

**Results, logs, history**

| What | Where | How long |
|---|---|---|
| state, times, exit code, reason, machine, definition version, who started it | run row, about 300 bytes *(est.)* | last 50 runs, always including the last success and last failure |
| who started or cancelled what | audit log | years |
| output | `Telemetry`, marked with run, index, attempt | its retention |
| unreported result and log | the node's disk | until the core and `Telemetry` confirm, within a size limit |

A Job is *healthy* when its last run succeeded and no start is overdue. A Job that has never run is *unknown*. Skipped and late starts are counted in the status. The core publishes the time of the last success and the start delay as metrics.

## 7. Operations

| Day | Operation | Effect | Can kermanich data be lost? |
|---|---|---|---|
| 1 | apply | changes the spec; starts nothing, except for a new `runOnce` key, which the plan shows | no |
| 1 | import a CronJob | creates a Job; different defaults, such as `overlap`, are written out and reported | no |
| 1 | adopt a cloud schedule | switches off the cloud's schedule first, then ours on. May miss a start, never doubles one | no |
| 1–2 | `run`, with parameters and a chosen scheduled time | acts, creates a run | no |
| 2 | `retry`, optionally only the failed copies | creates a run | no |
| 2 | `cancel` a run | acts | no; unfinished work |
| 2 | `pause` / `resume` | claim that expires, 24 h by default | no |
| 2 | `resolve` an `unknown` run | acts: a person says how it ended | no |
| 2 | `logs`, `exec` | opens a session | no |
| 3 | change class | changes the spec | no |
| 3 | delete | no new runs; active ones finish within their deadline | no; history rows go, audit stays |

**What the deletion gate cannot see:** a container may delete anything its credentials allow. The plan therefore lists, for each Job, the things it may write to. The limit has to be the grant on those resources.

**GitOps**

| In Git | What happens |
|---|---|
| definition changed | next run uses it; active runs continue unchanged |
| synced again, or drift healed | nothing. Runs are not compared with Git |
| `runOnce` key reverted to an old one | nothing. Used keys are remembered, and the plan says so |
| copied to a second environment | its own schedule, history and keys. A `runOnce` key runs there too, and the plan shows it |
| target detached, then brought back | the Job keeps firing while detached; the ID, history and keys are still there |
| deleted, then created again | a new Job. `runOnce` runs again, and the plan shows it |

A Job that must run once for the whole organisation belongs in exactly one target. Installations do not coordinate schedules.

## 8. Swapping the class

**Live.** Active runs finish where they are and the next run starts on the new class. The schedule, history and keys are ours, so they stay. The plan checks that the new side can reach everything in `uses`, and fails if it lacks a feature in use.

## 9. When things fail

| Failure | Result |
|---|---|
| Control plane down | active runs finish; nodes retry in place, enforce deadlines and keep results. New starts are late |
| Image cannot be pulled, or no capacity | one run waits, with the reason, until its deadline. `overlap: skip` prevents a pile |
| Program exits with an error | retried with a pause, then `failed` |
| Run becomes `unknown` | it counts as still running, so the next start is skipped until it is resolved or its deadline is certain to have passed |
| Cloud call has an unclear result | looked up by run ID. With `atMostOnce` and no way to tell: stop and ask |
| `Telemetry` down | runs go on; logs wait on the node |
| Cell down | its schedules do not fire. No other cell takes over |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| A release merged during a closed sync window. In 2 of 5 regions Argo CD treated it as drift, and healing drift skips hooks. New code ran 36 to 44 minutes on the old schema, shown as healthy | [CNCF blog, Nov 2026](https://www.cncf.io/blog/2026/11/20/when-a-sync-window-closes-how-argo-cd-self-heal-skipped-the-migration-hook/) | The migration belongs to the version change, not to the sync. A service has no other way to a new version than its rollout |
| Argo CD warns against automatic clean-up of hook Jobs: the sync can wait for a Job that is gone. Flux has to delete and recreate a Job to change it | [Argo CD](https://argo-cd.readthedocs.io/en/stable/user-guide/sync-waves/), [Flux](https://fluxcd.io/flux/use-cases/running-jobs/) | Definition and run are separate. No immutable fields, and clean-up never touches what Git compares |
| A reindex Job with `restartPolicy: Never` ate a whole node, was started again on the next, and took them down one by one | [Universe, 2017](http://status.universe.com/incidents/115n3vxqwzcf) | Losing a machine counts as an attempt from the second time. 3 attempts instead of 6 retries, in one field. Memory limits required from `Pod` |
| A CronJob with a missing image made a new stuck pod at every start, until all nodes were at their pod limit. Closed as "not planned", because the defaults cannot change any more | [kubernetes #76570](https://github.com/kubernetes/kubernetes/issues/76570) | `overlap: skip` is the default, and a waiting run counts as active |
| A four-node cluster gathered over 100,000 finished Jobs in a year, and etcd slowed until the cluster was unavailable. Zalando names "no automatic job cleanup" behind an API server outage around a CronJob; the fix added a deadline (the slides do not spell out the mechanism) | KEP-592, user stories; [slides, 2019](https://www.slideshare.net/slideshow/lets-talk-about-failures-with-kubernetes-hamburg-meetup/131463810) | Runs are capped rows, and clean-up is not an option to switch on. A default deadline |
| A cluster was switched off every night. After more than 100 missed starts, CronJobs never started again. Reported in 2017, closed in 2021 with the new controller, which warns and starts the latest one | [kubernetes #42649](https://github.com/kubernetes/kubernetes/issues/42649) | Search backwards from now. No counting, no limit |
| Changing a schedule, or ending a suspension, starts a missed run at once. One user reports a cost of thousands of dollars | [kubernetes #63371](https://github.com/kubernetes/kubernetes/issues/63371), [docs](https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/) | Both count from now |
| GitLab's backup job was failing silently. Its error mails were rejected by the receiver, so nobody knew until the backup was needed | [GitLab, 2017](https://about.gitlab.com/blog/postmortem-of-database-outage-of-january-31/) | Health is "the last run succeeded, none is overdue", not "no error seen" |
| In us-east-1, ECS, EKS and Fargate had container launch failures over about 14 hours | [AWS, Oct 2025](https://aws.amazon.com/message/101925/) | Missing capacity uses no attempt. Late starts are spread. The cloud's own scheduler would not have helped |
| Fargate stops standalone tasks for maintenance and never replaces them. Azure warns that maintenance may interrupt long replicas | [AWS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task-maintenance.html), [Azure](https://learn.microsoft.com/en-us/azure/container-apps/jobs) | Our engine makes the retries, and maintenance counts as an interruption |
| Whoever may start an Azure job may replace its image, and so read its secrets | [Azure](https://learn.microsoft.com/en-us/azure/container-apps/jobs) | `run` accepts declared parameters only |
| A regular clean-up task at Cloudflare sent a filter with an empty value. The server returned everything, and about 1,100 prefixes were withdrawn | [Cloudflare, Feb 2026](https://blog.cloudflare.com/cloudflare-outage-february-20-2026/) | Parameters are typed, and empty is an error. The plan lists what a Job may write to |

I found no public post-mortem for the often-told story of a CronJob creating thousands of overlapping pods; #76570 is the closest.

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| Kubernetes `1218fe6f2048`, `pkg/controller/cronjob/cronjob_controllerv2.go`, `utils.go` | name from the scheduled time, so a crash cannot start twice; only the latest missed start | no estimate from intervals; a skipped start is recorded. Their code admits that `Forbid` can overlap; ours is one transaction |
| same, `pkg/controller/job/job_controller.go`, `pkg/apis/batch/validation/validation.go:894` | pause of 10 s to 10 min | the pod template is immutable there |
| enhancements `c8f520d67403`: KEP-3329, 3850, 3939, 2307, 753 | exit-code rules, attempts per copy, waiting for the old pod, results counted before clean-up, helpers that end with the job | defaults instead of options. The rule language shrinks to `noRetryOn`, because interruptions are recognised without rules |
| same: KEP-4671 (beta in 1.37), KEP-5547 (beta planned for 1.38) | all or nothing | one transaction in one store, so no separate group object |
| [robfig/cron tests](https://raw.githubusercontent.com/robfig/cron/v3.0.1/spec_test.go), used by CronJob | – | in the spring a 02:00 job is skipped, in the autumn a 01:00 job runs twice. We follow [Vixie cron's rule](https://man.archlinux.org/man/cron.8.en.raw) instead |
| [Google SRE book, ch. 24](https://sre.google/sre-book/distributed-periodic-scheduling/) | record the launch before doing it, under a name fixed in advance; free choice of minute against the midnight rush (`spread`) | Google prefers a skipped launch to a doubled one. We default to at least once, because one late run is what most nightly jobs need, and offer `atMostOnce` |
| [EventBridge Scheduler](https://docs.aws.amazon.com/scheduler/latest/UserGuide/schedule-types.html) | time zones, flexible window | it skips a missing hour; we run right after it |
| terraform-provider-google `e0751db135cc`, `resource_cloud_run_v2_job.go:880` | `run_execution_token`: a changed string in the configuration starts one run. The model for `runOnce` | we remember every used key |
| aws-models `fb6d69ae26df` (ECS, Batch, Scheduler); azure-rest-api-specs `da3bbe59ba9d`, `Jobs.json` | tokens, limits and look-ups in section 5 | – |

## 12. Hardest problems and cost

1. **`unknown` is honest and annoying.** People expect failed or succeeded. It appears only with `atMostOnce`, or when a cloud result is gone.
2. **Same meaning on four platforms.** Telling interruptions from failures depends on each cloud's reason texts, which can change.
3. **Repeatable programs.** The default may run one twice. We can only hand over the run ID and say so in the plan.
4. **`startTogether`** needs large transactions in the scheduler, which is the most contended part of a cell.

Cost *(est.)*: about the size of the `Service` controller. Each cloud adds an adapter, mostly the work of testing interruptions. `startTogether` is half as much again and can come later.

## 13. Needs from others

- **`Pod`:** a mark for helper containers, required or defaulted memory limits, logs kept on disk until delivered.
- **`Service`:** a `rollout.before` and `after` list of Jobs, in the rollout workflow only.
- **`Volume`:** cutting off a lost machine, as a fact a Job can wait for.
- **`Domain`:** names for the copies of one run, only while it lasts.
- **`Telemetry`:** run, index and attempt on every line, a delivery confirmation, and alarms on "last success too old".
- **`Postgres`, `Bucket` and others:** grants that separate reading, writing and deleting.
- **Core:** a run row as its own small type; timers with time zones; a check that replicas agree on the time; machine states *lost* and *cut off*; nodes that remember started run IDs.

## 14. Open questions

1. **Are runs operations?** IDEA.md says operations on one resource run one at a time. Runs need `overlap: allow` and far smaller rows. *Recommended: a run is its own row type with the same audit and grants, and that sentence in IDEA.md gets an exception.*
2. **Should `schedule` be a shared type in the core?** Postgres backups, workflows and maintenance windows need the same time zones and missed-start rules. *Recommended: yes, one type and one implementation. Not a separate `Schedule` resource, because that would split each task in two.*
3. **May Git start a run at all (`runOnce`)?** It bends "Git holds state, runs are events", but teams without command access need a reviewed way. *Recommended: yes, with an explicit key, never by noticing a changed image.*
4. **Is `startTogether` in the first version?** *Recommended: reserve the field and let the plan reject it until plain runs are proven.*
5. **Should cloud classes be able to let the cloud fire the schedule**, so that starts do not depend on our control plane? *Recommended: not at first. It would bring back different clock rules and unrecorded runs.*
