# Telemetry

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

`Telemetry` is a rule for a namespace and everything below it: where logs, metrics and traces go, how long they are kept, and how much may be sent. It also defines **the one question that rollouts, autoscaling and alerts ask**: "is this healthy?", with an answer that can be "I cannot tell" (section 6).

- **You normally write nothing.** Bootstrap creates one `Telemetry` at the root: class `local` on a single machine, `standard` from three nodes up. Namespaces inherit it field by field, and the nearest value wins. Limits and redaction rules can only be tightened.
- A `Telemetry` in a child namespace starts a new store only if it names another class.
- **With no store at all** (class `local`) these still work: `logs` from the node's disk, live CPU, memory and restarts, the standard rollout checks, and scaling on live numbers.

**It is not:**
- the audit log. That is written in the same transaction as the change, is never dropped or sampled, and goes from the core to a `Bucket`. Telemetry may drop data by design, so it cannot be evidence. It receives a copy of "operation started / finished" events, only to draw them next to the metrics.
- a channel for billing or business events. Use a `Stream`.
- dashboards (section 14).

## 2. Contract

**Sending is standard.** OTLP 1.x, stable for logs, metrics and traces; profiles are still in development ([spec](https://opentelemetry.io/docs/specs/otlp/)). gRPC on 4317, HTTP on 4318. Programs that only expose a Prometheus endpoint are scraped. Standard output and error are read as logs.

**Reading is only partly standard:**

| Signal | What we promise | What does not port |
|---|---|---|
| Metrics | PromQL over the Prometheus HTTP API | names, labels, some maths, limits |
| Logs | our own small read: by object, time, level, text, field, trace ID | everything else (LogsQL, Logs Insights, KQL) |
| Traces | by trace ID; list by service, time, duration, error | everything else |

No query standard exists for logs and traces. The CNCF working group's [charter](https://github.com/cncf/toc/issues/1034) ends at recommendations.

PromQL ports as a language, but a query often does not:
- CloudWatch writes a label as `"@resource.service.name"` ([docs](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch-PromQL-Querying.html)). Prometheus renames metrics to underscores by default ([docs](https://prometheus.io/docs/guides/opentelemetry/)). VictoriaMetrics keeps the original names.
- CloudWatch cuts results at 500 series and still answers HTTP 200 ([limits](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch-PromQL.html)).
- Google has no staleness handling and matches metric names only exactly ([docs](https://docs.cloud.google.com/monitoring/promql)).
- `rate()` on delta histograms returns "an incorrect result without a warning" on CloudWatch.

So **standard checks have names, and kermanich writes the query for each class.** Hand-written PromQL is allowed, but the plan marks it as tied to the class.

## 3. Example

Nothing is needed to start. A team that wants longer logs and some traces:

```yaml
kind: Telemetry
name: shop
spec:
  logs:   {keep: 30d}
  traces: {keep: 3d, sample: 10%}
```

Sending a copy to a vendor, and an alert:

```yaml
kind: Telemetry
name: default
spec:
  alsoSend:
    - {to: "https://otlp.vendor.example", signals: [traces], auth: Secret/vendor-key}
---
kind: Alert
name: checkout-errors
spec:
  about: Service/checkout
  check: {errorRate: {max: 1%}}
  for: 5m
  notify: [Secret/oncall-webhook]
```

## 4. Fields

No change here restarts a workload. The address that programs send to never changes.

| Field | Meaning | Default | A change |
|---|---|---|---|
| `class` | store and collection | inherited | section 8 |
| `logs.keep`, `metrics.keep`, `traces.keep` | kept at least this long. The plan fails if the class cannot do it | class value; traces off | in place; **shortening loses data** |
| `logs.deleteBy` | legal maximum age. The plan fails if the class cannot do it | none | in place; loses data |
| `logs.minLevel` | drop below this level, for logs that carry one | none | in place |
| `traces.sample` | share kept, decided from the trace ID, so every node keeps the same traces | 100% once on | in place |
| `limits.series` | active metric series: per copy and per namespace | 10,000 / 200,000 *(estimate)* | in place |
| `limits.perDay` | accepted volume, a budget: every ancestor's limit applies | none | in place |
| `redact` | extra patterns and field names to blank | built-in list | in place; children only add |
| `alsoSend` | further OTLP destinations | none | in place |

Two settings belong to the program and so to `Pod`: `metrics: {port, path, every}` for scraping, and `logs: {maxRate, whenFull: drop | block}`.

## 5. Classes

| Class | Grade | Implementation | Survives | Reads | Footprint |
|---|---|---|---|---|---|
| `local` | dev | node disk and memory only | nothing | standard checks | no extra process |
| `small` | dev | one VictoriaMetrics, one VictoriaLogs | process | PromQL | about 150 MiB idle *(estimate)* |
| `standard` | production | two independent copies of each, on two machines | machine | PromQL | 4 processes, about 500 MiB idle, 2 GiB limit each *(estimate)* |
| `aws` | production | CloudWatch [OTLP endpoints](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch-OTLPEndpoint.html) | zone | PromQL, Logs Insights | none |
| `google` | production | [Telemetry API](https://docs.cloud.google.com/stackdriver/docs/otlp/overview) | zone | PromQL, SQL | none |
| `azure` | production | [Azure Monitor OTLP](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/opentelemetry-protocol-ingestion) | zone | PromQL, KQL | none |
| `external` | as the vendor states | any OTLP endpoint, such as [Datadog](https://docs.datadoghq.com/opentelemetry/setup/otlp_ingest/) | – | **none promised** | none |

- `survives: zone` for the clouds is our reading, not a quoted promise.
- With `external`, hand-written PromQL checks and alerts fail in the plan. Standard checks keep working on our own nodes.
- **Cloud retention is often fixed:** CloudWatch metrics [15 months](https://aws.amazon.com/about-aws/whats-new/2026/06/amazon-cloudwatch-otel-metrics/), Azure metrics [18 months, and they cannot be deleted](https://learn.microsoft.com/en-us/azure/azure-monitor/metrics/azure-monitor-workspace-overview). CloudWatch takes 1,000 data points per request over HTTP only, so the exporter splits batches.
- Each class also states a typical `delay` until a sample can be queried. Google says [3 to 7 seconds for your own metrics and up to 240 for its services](https://docs.cloud.google.com/monitoring/api/v3/latency-n-retention). Where no number is published, we measure it (section 9).

### Which store for our own nodes

Licences and releases read from GitHub on 2026-12-19 (GreptimeDB's version from its docs). All had commits in the last week.

| Engine | Licence | Signals | Data on object storage | Verdict |
|---|---|---|---|---|
| **VictoriaMetrics** 1.158 | Apache-2.0 | metrics | backups only | **default** |
| **VictoriaLogs** 1.56 | Apache-2.0 | logs | no, [on the roadmap](https://github.com/VictoriaMetrics/VictoriaLogs/blob/master/docs/victorialogs/Roadmap.md) | **default** |
| VictoriaTraces 0.13 | Apache-2.0 | traces | no | added only when `traces` is on; best effort until 1.0 |
| Prometheus 3.17 | Apache-2.0 | metrics | no | the fallback. OTLP is off by default, delta support experimental |
| Thanos 0.42 | Apache-2.0 | metrics | yes | several extra components around Prometheus |
| Mimir, Loki, Tempo | **AGPL-3.0** | one each | yes | not shipped. Mimir 3's new architecture also [needs Kafka](https://grafana.com/docs/mimir/next/release-notes/v3.0/) |
| ClickHouse 26.11 | Apache-2.0 | all, through SQL | yes | good engine, but we would have to build the schema and PromQL on top |
| Quickwit 0.9 | Apache-2.0 | logs, traces | yes | [owned by Datadog](https://quickwit.io/blog/quickwit-joins-datadog) since 2025, direction unclear |
| GreptimeDB 1.3 | Apache-2.0 | all three | yes | **watch.** Rust, one engine. 1.0 came in [April 2026](https://greptime.com/blogs/2026-04-14-greptimedb-v1-ga-release); its own tests give [89 to 95% PromQL agreement](https://docs.greptime.com/user-guide/query-data/promql/) |

**Why VictoriaMetrics and VictoriaLogs:** one process and one directory each, OTLP input, a series limit that drops new series and keeps old ones, and forced query filters for tenants. **What it costs:** one company behind it, data on local disks, and [a paid edition](https://docs.victoriametrics.com/victoriametrics/enterprise/) that holds per-namespace retention, downsampling and mTLS. So `standard` offers fixed retention tiers (one by default: metrics 90 days, logs 30 days). A second tier is a second set of processes.

## 6. How it works on our own nodes

### Collection
One small Rust **telemetry worker** per node, separate from the node agent, with its own memory limit (30 MiB normal, 64 MiB hard *(estimate)*). Killing it never touches a workload.

- **Logs:** the process that holds a copy's output writes it to segments on disk. The worker sends from there. The same code writes, sends and deletes, so rotation cannot race with a reader. It knows what has been delivered, and a finished `Job` keeps its log on the node until then.
- **OTLP:** every program gets `OTEL_EXPORTER_OTLP_ENDPOINT` with an address on its own node. The worker sets namespace, object, version and copy from the connection, so a program cannot pose as another.
- **Prometheus endpoints:** scraped by the worker on the same node. No central discovery.
- **Node numbers:** cgroups, pressure, disks, and connection counts from our datapath.
- **Delta counters become cumulative here**, because only here do all points of one copy pass by.
- **On ECS, Cloud Run and similar there is no worker.** Output goes to the provider's log service, and a Collector sidecar takes OTLP at the same local address.

Why not the OpenTelemetry Collector (Apache-2.0, Go) or Vector (MPL-2.0, Rust)? Both are healthy. But we need exact drop counts, limits per copy, redaction that knows the copy's secrets, and the live path, within 100 MiB for all node agents. For transformations or tail sampling, run a Collector as a normal `Service` and point `alsoSend` at it.

### A copy logs 100 MB per second
1. Its output is always read, so **the program is never blocked**. `whenFull: block` is the opt-in for programs where a missing line is worse than a stall.
2. Above `maxRate` (1 MiB/s, burst 50 MiB *(estimate)*) whole lines are dropped and counted.
3. The gap is written into the log itself: `kermanich: dropped 1482113 lines (944 MiB) in 10 s, limit 1 MiB/s`.
4. The `Service` shows the condition `LogsDropped`, and a metric counts drops by signal and reason. **Nothing is dropped silently.**

Recent logs on disk are capped at 50 MiB per copy and 2 GiB per node.

### A destination is down
- Each destination has its own sender and disk queue (2 GiB *(estimate)*), so one stuck destination cannot stop another. Metrics and logs have separate shares. The oldest data goes first, and is counted.
- After recovery, fresh data goes first and the backlog follows beside it at a limited rate.
- Data the server rejects in an OTLP partial success is not retried, as the spec demands, and counts as dropped.

### Storage
The worker sends everything to both copies. A copy that was down catches up from the node queues. If it was away longer than they last, it is marked incomplete for that period and reads use the other one. A lost machine gets a new copy, filled from a snapshot of the other.

Beside each copy runs a small **telemetry gate** (about 30 MiB *(estimate)*). It is the only way in and out: it checks who sends, limits queries to the caller's namespaces, caps their cost, and answers health questions.

### The health question

Other designs use this interface:

```yaml
ask:
  about: Service/checkout
  version: 7c1e
  copies: 12                # how many should report
  measure: errorRate        # a standard name, or promql: "…"
  witness: "…"              # required with promql: a selector that must have data
  window: 5m
  maxAge: 45s               # default: two sample intervals plus the class's delay
  minEvents: 100            # for ratios
  perCopy: false            # true: one answer per copy, to compare them
answer:
  state: value              # value | no_data | stale | partial | failed
  value: 0.004              # present only with value and partial
  events: 18230
  seen: 12
  newest: "2026-12-19T15:04:10Z"
  source: live              # live | store
  reason: ""
```

Why a `witness`: a counter that does not exist because nothing failed looks the same as a program that reports nothing. "No errors" counts only when the requests themselves were seen.

States are tested in this order, and the first match wins:

| State | Exact meaning | Rollout | Autoscaling | Alert |
|---|---|---|---|---|
| `failed` | no usable answer: timeout, refused, rate limit, **result cut short** | unknown | hold | cannot see |
| `no_data` | answered, but the witness is empty, or has fewer than `minEvents` | unknown | hold | cannot see; quiet if only too few events |
| `stale` | newest witness sample is older than `maxAge` | unknown | hold | cannot see |
| `partial` | fresh, but fewer copies than expected | **bad value: fails. Good value: unknown** | missing copies count as "on target" when shrinking and "idle" when growing | as rollout |
| `value` | fresh and complete | passes or fails | both directions | fires or clears |

There is no option to read an empty answer as a number.

**What a rollout does with "unknown":** the split stays, and the watch period stops counting. At the step's deadline it asks the same question about the stable version:
- **Stable has a value, the new version has none:** the new version fails. Go back, mark it rejected, open the revert pull request.
- **Stable is unknown too:** we are blind, and the version may be fine. Stay, and ask a person. Without an answer within one hour, go back, but do not mark the version rejected.

A person can continue a blind rollout with a recorded reason. Otherwise a broken store could block the fix for the store.

**What "hold" means for autoscaling:** never shrink. After 3 minutes, grow to the rule's `fallback` count if that is higher. Other rules still count, and the highest result wins.

**Default checks need no traffic and no store:** started, ready, restarts, out-of-memory kills. Error rate and latency need a program that reports them, or a `Route` in front. `Service` alone sees only connections.

### The live path
Workers keep 15 minutes of standard numbers in memory, plus any metric named in a scaling rule or check. For objects that scale or roll out, they report it to the cell every 10 seconds over the connection that already exists. The cell keeps it in memory and never logs it. The cell answers live questions itself, so **scaling and default checks work with the store down.** After a cell changes its leader, the numbers return within about 20 seconds *(estimate)*; until then the answer is `no_data`.

The live path exists only on our own nodes. Cloud Run and Lambda scale themselves.

### kermanich's own health
- Every kermanich process keeps its last 15 minutes of logs and metrics in memory and serves them directly. `kermanich status` reads them there, **not from the store**.
- A copy goes to the root `Telemetry`. No safety decision depends on it.
- Every minute each worker sends a numbered test line and test metric. The gate looks for them at the other end. That proves the whole path, measures its `delay`, and reports gaps.
- The installation also calls an outside address every minute. Another installation can be that address. Silence raises the alarm there.

### Cost and private data
- Labels that identify a source are fixed: namespace, object, version, container, copy, and for a `Job` also run, index and attempt. Other resource attributes are stored but are not labels.
- Over the series limit, new series are dropped, old ones stay, and the status names the metric and label that caused it. Over `perDay`, traces go first, then logs; numbers used by checks and scaling are never cut.
- Values of the `Secret`s a copy received are blanked before its lines reach the disk, including their base64 form. So are fields called `authorization`, `cookie`, `password` or `token`.
- **Not promised:** values the program changed, and personal data in free text. No filter finds those reliably.
- Reading logs needs its own grant, and each read session appears in the audit log.

## 7. Operations

| Day | Operation | Effect | Loses data |
|---|---|---|---|
| 1 | create; import Prometheus scrape settings and rules | changes the spec | no |
| 1 | `test`: send a line, a metric and a trace, and find them | acts only | no |
| 2 | `logs`, `query` | opens a session | no |
| 2 | `boost --for 1h`: full traces and debug level for one object | holds an expiring claim | no |
| 2 | `top`: what costs most, by object, metric and label | reads | no |
| 2 | upgrade the store, one copy at a time | changes the spec | no |
| 2 | `purge`: remove leaked secrets or a person's data. Slow, and impossible for metrics on Azure | acts only | **yes, signed** |
| 2 | shorten `keep`, set `deleteBy` | changes the spec | **yes, signed** |
| 3 | move to another class | proposes a cutover | no |
| 3 | `retire` the old store | changes the spec | **yes, signed** |

Dropping data over a limit is not an operation. It needs no signature, but it is always counted.

## 8. Swapping the class

**Sending swaps live. History starts empty and is not moved.**

1. The new store becomes a second destination. Both run.
2. kermanich runs every hand-written check and alert against both and lists those that find nothing on the new side. This catches renamed metrics.
3. Reading switches once the new store covers the longest window in use, and at least one day.
4. The old store stays readable until its data expires, or until a signed `retire`. The gate says which store holds which dates. It does not merge them.

The cost is paying twice during the overlap.

## 9. When things fail

| What fails | What happens |
|---|---|
| One copy of the store | reads use the other; the node queues refill it |
| Both copies | live path continues; hand-written checks answer `failed`; queues fill, then drop the oldest, counted |
| Telemetry worker | restarts and continues from disk. OTLP sent meanwhile is retried by the program or lost |
| Node lost | its unsent logs are lost; answers become `partial` |
| Store disk fills up | warning at 30% free; at 20% the gate stops intake, the node queues hold, and the `Volume` must grow. At 100% VictoriaLogs turns [read-only and cannot drop old data](https://docs.victoriametrics.com/victorialogs/) |
| Control plane down | collecting, storing and reading continue; no scaling or rollouts |
| Settings empty or unreadable | the worker keeps the last good ones |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| A new telemetry service made every node run expensive Kubernetes API calls. API servers and DNS failed, and the overload blocked the rollback | [OpenAI, Dec 2024](https://status.openai.com/incidents/ctrsv3lwd797) | Workers never query the core. Settings arrive with the workload. Worker changes roll out in node groups |
| Kinesis failed and took CloudWatch along. Alarms had no data, reactive autoscaling stalled, and Lambda hosts ran short of memory **because metrics were buffered there** | [AWS, Nov 2020](https://aws.amazon.com/message/11201/) | The live path. Buffers are on disk, capped, and outside the workloads' memory |
| Telemetry depended on the Consul cluster it monitored, so it was missing during a 73-hour outage | [Roblox, 2021](https://about.roblox.com/newsroom/2022/01/roblox-return-to-service-10-28-10-31-2021) | kermanich processes serve their own health directly |
| The status page was down with the cloud, and customers' monitoring in the same cloud failed too | [Google Cloud, June 2025](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW) | The outside heartbeat |
| A blank configuration meant "send everything", buffers grew 40-fold, and 55% of customer logs were lost in 3.5 hours. Limits existed but were not configured | [Cloudflare, Nov 2024](https://blog.cloudflare.com/cloudflare-incident-on-november-14-2024-resulting-in-lost-logs/) | Empty settings mean "keep the last ones". Every limit has a default |
| A bug in a monitoring agent stopped uploads for weeks, and security logs were lost for good | [Microsoft, Sept 2024](https://www.helpnetsecurity.com/2024/10/18/microsoft-lost-cloud-security-logs/) (press report) | One sender per destination, and numbered test lines end to end |
| At about 1,000 lines a second, 10 MB rotation outran the log agents and whole chunks vanished. "Not a fix", said the engineer about larger files | [OpenShift bug 1741955](https://bugzilla.redhat.com/show_bug.cgi?id=1741955) | The writer also sends and deletes. No second program follows files |
| ECS changed its default from blocking to non-blocking logs "to prioritize task availability over logging" | [AWS, June 2025](https://docs.aws.amazon.com/AmazonECS/latest/APIReference/API_LogConfiguration.html) | Drop by default, but always with a count |
| KEDA's Prometheus scaler returns 0 for an empty result by default. The Argo Rollouts manual shows `default(result, 0) < 0.05`, which passes without data | [KEDA source](https://github.com/kedacore/keda/blob/main/pkg/scalers/prometheus_scaler.go), [Argo docs](https://argo-rollouts.readthedocs.io/en/stable/features/analysis/) | `state` is separate from `value`, the witness is mandatory, and no setting turns "empty" into a number |
| In a CloudWatch Metrics Insights alarm over several series, a series that disappears becomes `OK`, whatever the missing-data setting says | [AWS docs](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/alarms-and-missing-data.html) | A vanished series means "cannot see", and that notifies |
| Prometheus crash-looped out of memory until its write-ahead log was removed by hand, about 45 minutes | [GitLab, Jan 2022](https://gitlab.com/gitlab-com/gl-infra/production/-/issues/6241) | Series limits on the node, before the store. Two copies. Scaling does not need them |
| A log agent without a memory limit drove nodes out of memory, twice | [Blue Matador, 2019](https://bluematador.com/blog/post-mortem-kubernetes-node-oom) | The worker has a hard limit of its own |
| A vendor's monitoring layer pushed CloudWatch costs to 1.5 times, and X-Ray to about 3 times, the Lambda costs it watched | [Courier](https://dev.to/courier/how-we-kept-datadog-from-blowing-up-our-aws-bill-3f) | Traces are off until asked for. Daily volume is a budget, and `top` shows who spends it |

We found no first-hand report of an outage caused by a failed metrics-server or Prometheus adapter, only issues and vendor troubleshooting pages.

## 11. Prior art read

| Where | What we take | What we do differently |
|---|---|---|
| `kubernetes` `1218fe6f2048`, `pkg/controller/podautoscaler/replica_calculator.go` | Missing copies never change the direction of scaling | The rule is part of the answer, not hidden in one controller |
| same, `pkg/controller/podautoscaler/metrics/client.go` | Sample time and window travel with the value | There, the returned time is the **first** pod's only, and a missing container is a log line. We return the newest sample time and the number of copies seen |
| same, `pkg/kubelet/logs/container_log_manager.go` and `v1beta1/defaults.go` | 5 × 10 MiB per container | There, size is checked every 10 s by one worker. 100 MB/s is 1 GB between two checks. We cap while writing |
| `enhancements` `c8f520d67403`, KEP-5679 | Fallback copies after 3 minutes, measured in time, not in failures | It covers external metrics only. We cover all |
| same, KEP-1753 | Kubernetes added log sanitising in 1.20 and removed it in 1.24, for performance and support cost | We match known values only, not types by reflection |
| [Azure autoscale](https://learn.microsoft.com/en-us/azure/azure-monitor/autoscale/autoscale-best-practices) | Without metrics: grow to a default count, never shrink | the same |
| `conmon-rs` `1605b2c0508a`, `container_io/drain.rs` | Time limits when draining output after exit | the same |
| VictoriaMetrics docs, [vmagent](https://docs.victoriametrics.com/victoriametrics/vmagent/) | One disk queue per destination, oldest dropped first, fresh data beside the backlog | we count drops per object |
| [Loki on labels](https://grafana.com/docs/loki/latest/get-started/labels/cardinality/) | Labels say where a line came from, not what is in it | users cannot add identity labels at all |

## 12. Hardest problems and cost

1. **The worker is real code:** OTLP in and out, Prometheus parsing, delta conversion, disk queues, redaction. Roughly 10,000 to 15,000 lines of Rust *(estimate)*. Existing crates cover the protocols.
2. **Standard checks on every class.** Each must mean the same on four query engines. This needs a conformance test with known input, run against real cloud accounts.
3. **Quiet services.** With few requests an error rate is always `no_data`. Default checks avoid this; a service that wants more needs a synthetic request.
4. **One store per installation.** One machine's size is the limit, a few million active series *(estimate)*. Larger installations need a store per cell, and then only standard checks can be added up across cells.
5. **Retention on our own nodes is coarse**, because the free engine has one value per process.

## 13. Needs from others

- **`Pod`:** the two blocks from section 4; a holder process per copy that writes output to disk and survives an agent restart; the fixed OTLP variables.
- **`Service`:** uses `ask`/`answer` as defined, with `fallback` in scaling rules and a `witness` in hand-written checks.
- **`Route`:** requests, errors and latency per target version on the live path.
- **`Stream`, `Queue`:** lag and depth on the live path, as scaling signals.
- **`Secret`:** the values of a copy's secrets to its log writer.
- **`Volume`, `StatefulService`:** local disks for two copies that are never on the same machine.
- **Core:** a memory-only channel from node to cell; timers for checks; an audit entry for each read session.
- **README:** a class may state promises of its own type. We need `query` and `delay`.

## 14. Open questions

1. **Are alerts in scope?** Recommended: yes, but small. An alert is a health question that keeps running, so it reuses `ask`/`answer` and posts to a webhook. On-call plans, silencing and grouping stay with other tools.
2. **Are dashboards in scope?** Recommended: no. The console shows a fixed page per object. Anything that reads Prometheus can connect to the gate.
3. **VictoriaMetrics and VictoriaLogs, or GreptimeDB?** Recommended: the first two now. Look again in a year, because one Rust engine on object storage would remove three of our compromises. The contract lets us swap.
4. **Should `ask`/`answer` live here or in `Service`?** Recommended: here. Workflows, alerts, `Postgres` upgrades and `Config` rollouts need it as well.
5. **After an hour of blindness, go back or stay?** Recommended: go back, because the old version is proven. The price is that a long store outage undoes good rollouts that use hand-written checks.
