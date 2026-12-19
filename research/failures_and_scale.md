# Control-plane failures, operability rules, and scale targets (as of 19 Dec 2026)

Marks: **[S]** = seen only as a search extract or secondary report, full page not read. **[D]** = disputed. **PROPOSED** = my design target, not a sourced fact. Everything else was read at the linked page (some pages through an extraction tool, so check wording before quoting verbatim). Incidents 3, 4 and 5 were read from Internet Archive copies of the linked pages.

## Ten most decision-relevant findings

1. **"Nothing" was read as an instruction in five incidents.** Empty query flag (Cloudflare, Feb 2026), empty repo list (Adevinta, 2024), no valid namespaces (Skyscanner, 2021), missing state file (DataTalks.Club, Feb 2026), blank parameter (UniSuper, 2024). Each led to deletion. In a sixth (Google, Jun 2025) blank fields crashed the service. Rule: absence never means delete. Deletion needs an explicit, typed, durable tombstone. This breaks with Terraform's "removed from config = destroy".
2. **The worst outages were instant global replication of bad data or config, not bad binaries.** Google Jun 2025, Cloudflare Nov and Dec 2025, Azure Front Door Oct 2025. A namespace tree whose definitions act on a whole sub-tree is exactly such a channel, so definitions must roll out cell by cell.
3. **Pure event-driven control is unsafe.** AWS calls CloudTrail-sourced events best effort, Azure Resource Graph runs a full scan to catch missed notifications, and simulation found a lost-event watch bug in every stable etcd release. Use events as hints and level-triggered reconciliation as truth.
4. **Static stability is only as long as the shortest cache, lease or certificate.** Railway's running workloads became unreachable about 15 minutes after its control plane died (May 2026). OpenAI's DNS caches bought about 20 minutes (Dec 2024).
5. **Cells contain faults only if changes are also staged by cell.** Datadog lost five regions on three clouds to one unattended OS update. OpenAI's change reached all clusters in about 30 minutes.
6. **Destruction is faster than recovery, by quota.** Default EC2 limits allow a burst of 1,000 terminations then 20/s, but a burst of 1,000 starts then 2/s. Deletion needs its own velocity limit inside the platform.
7. **Recovery paths fail when they depend on the thing that broke.** Facebook, AWS 2021, OpenAI, Cloudflare, Reddit and Google's own status page. Break-glass and restore must be separate and drilled.
8. **Generated controllers are the largest new risk.** Sieve found 46 bugs in ten popular hand-written controllers and Acto found 56 in eleven operators. Bulk-converted controllers must not hold raw delete rights.
9. **Upgrades are a major weak spot, but I found no survey ranking them the top complaint.** Cost, culture and compliance rank first. Only 13% have fully automated cluster upgrades.
10. **Per-resource polling does not scale, but bulk listing does.** 100,000 single GETs take about 67–83 minutes of one full Azure or EC2 read budget. Use bulk inventory plus events plus slow full sweeps.

## 1. Which documented incidents matter, and what did each teach?

### Takeaway
Thirty incidents reduce to seven mechanisms: absence read as intent, instant global propagation, overload that sustains itself, races between automations, circular recovery dependencies, hidden shared coupling, and over-powered credentials.

### Cited Findings

**Kubernetes and GitOps**

| # | Incident | Mechanism and impact | Lesson |
|---|---|---|---|
| 1 | [Monzo, Oct 2017](https://community.monzo.com/t/resolved-current-account-payments-may-fail-major-outage-27-10-2017/26296/95) | An etcd client bug after a cluster resize stalled updates. Restarting every linkerd then exposed a parser crash on a service with no endpoints. Full platform outage. | Empty collections are normal input. Do not restart a whole fleet as a diagnostic. |
| 2 | [Spotify, reported 2019](https://k8s.af/) | Production clusters deleted by accident, [twice](https://www.itmedia.co.jp/news/article/1907/08/1190708074/) [S]. Almost no user impact because services could fail over to non-Kubernetes instances [S]. | Keep a path that does not need the new platform during migration. |
| 3 | [Target, 2019](https://medium.com/@daniel.p.woods/on-infrastructure-at-scale-a-cascading-failure-of-distributed-systems-7cff2a3cd2df) | A Kafka network fault raised sidecar CPU, nodes went unhealthy, and rescheduling created about 41,000 instances that poisoned Consul gossip. | "Smaller clusters, more of them." Rate-limit rescheduling. |
| 4 | [Jetstack/GKE webhook, 2019](https://blog.jetstack.io/blog/gke-webhook-outage) | An unreachable policy webhook blocked API writes during a master upgrade. Nodes could not report health, so auto-repair recreated them. | Policy must never gate heartbeats or system namespaces. |
| 5 | [Skyscanner, Aug 2021](https://medium.com/@SkyscannerEng/how-a-couple-of-characters-brought-down-our-site-356ccaf1fbc3) | Missing `{{ }}` in a root template left no valid namespaces. Argo CD deleted all 478 services in every region. Over 4 hours. Backups were intact, but an IAM change made them hard to reach. | Root config needs staged rollout and a deletion cap. |
| 6 | [InfluxData, reported 2022](https://www.influxdata.com/blog/deleting-production-steps-how-fix-it/) | A name collision between two Argo CD apps deleted a production environment. Just under 6 hours. `Retain` volumes saved the data. | One owner per object. Stateful data outlives its controller object. |
| 7 | [Reddit, Mar 2023](https://geek-cookbook.funkypenguin.co.nz/blog/2023/03/24/post-mortem-reddit-pi-day-kube-1.25/) (quotes the original post) | The 1.23→1.24 upgrade removed the `master` label used by an undocumented Calico route-reflector config. No supported downgrade, and the restore procedure was stale. [314 minutes](https://www.reddit.com/r/RedditEng/comments/11xx5o0/you_broke_reddit_the_piday_outage/) [S]. | Detect use of removed names before upgrading. Upgrades must be reversible. |
| 8 | [Datadog, Mar 2023](https://www.datadoghq.com/blog/2023-03-08-multiregion-infrastructure-connectivity-issue/) | Unattended systemd update restarted networkd, which deleted Cilium's routes. Tens of thousands of nodes, five regions, three clouds, all in the same 06:00–07:00 UTC window. | Own the node image. Regions share fate through schedules. |
| 9 | [Adevinta, Feb 2024](https://adevinta.com/?p=619529) | During GitHub Enterprise maintenance, the ApplicationSet controller "generated 0 applications" and began deleting the parent of all apps. Missing finalizers limited the damage. | An upstream error must never become an empty list. |
| 10 | [OpenAI, Dec 2024](https://status.openai.com/incidents/ctrsv3lwd797) | A telemetry agent on every node made costly API calls that grew with cluster size. API servers died, then DNS. Engineers could not reach the API to remove it. Over 4 hours. | Agent cost must be bounded per node. Data plane must not need the control plane. |

**Cloud control planes**

| # | Incident | Mechanism and impact | Lesson |
|---|---|---|---|
| 11 | [AWS S3, Feb 2017](https://aws.amazon.com/message/41926/) | One mistyped playbook input removed too many servers. Subsystems needed restarts not done for years. | Remove capacity slowly and enforce minimums. |
| 12 | [Google network, Jun 2019](https://status.cloud.google.com/incident/cloud-networking/19009) | Maintenance automation descheduled network control jobs in several locations. The network "failed static" for minutes, then withdrew routes. 3h19m–4h25m. | One automation must not act on independent clusters at once. |
| 13 | [Epic Games, Apr 2021](https://www.epicgames.com/site/en-US/expiration-date-4-6-2021) [S] | An internal wildcard certificate expired. Linear client retries then overloaded the launcher backend. About 5.5 hours. | Certificates need inventory, rotation and early alarms. |
| 14 | [Facebook, Oct 2021](https://engineering.fb.com/2021/10/05/networking-traffic/outage-details/) | A maintenance command cut the backbone and a bug in the audit tool let it through. DNS withdrew its routes. Out-of-band access was also down. | Guards are code and can fail. Keep independent access. |
| 15 | [AWS, Dec 2021](https://aws.amazon.com/message/12721/) | Automated scaling triggered a connection surge, and a latent backoff bug sustained it. Control APIs, monitoring and support cases failed. Running EC2 instances did not. | Control/data separation works. Monitoring must not share the failing network. |
| 16 | [Atlassian, Apr 2022](https://www.atlassian.com/engineering/post-incident-review-april-2022-outage) | A script received site IDs instead of app IDs, and the API accepted both. 883 sites deleted in 23 minutes, up to 14 days to restore. | Typed IDs, soft delete, rehearsed mass restore. |
| 17 | [UniSuper/Google, 2024](https://cloud.google.com/blog/products/infrastructure/details-of-google-cloud-gcve-incident) | A blank input set a hidden one-year term, and the private cloud was deleted with no notice. Backups in Cloud Storage survived. | No silent defaults on lifecycle fields. Keep backups elsewhere. |
| 18 | [AWS Kinesis, Jul 2024](https://aws.amazon.com/message/073024/) | A new cell manager got oversized status messages, judged healthy hosts dead and reshuffled work. Nearly 7 hours. | A cell manager is itself a control plane. Bound message size. |
| 19 | [Google Cloud, Jun 2025](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW) | Blank policy fields "replicated globally within seconds" and hit an unflagged null pointer everywhere. Restart herd in us-central1. | Stage data like code. Flags off by default. Jittered restarts. |
| 20 | [AWS us-east-1, Oct 2025](https://aws.amazon.com/message/101925/) | A slow DNS Enactor applied an old plan after its freshness check had gone stale. Cleanup then deleted the active plan. The droplet manager entered "congestive collapse". About 14.5 hours in total. | Fence writes at the commit point. Never clean up what is live. |
| 21 | [Azure Front Door, 29 Oct 2025](https://azure.status.microsoft/en-us/status/history/?trackingId=YKYN-BWZ) | Valid changes made across two control-plane versions produced incompatible metadata. The crash came about 5 minutes later, but stages advanced about every minute. The bad config also entered the "last known good" snapshot. | Bake time must exceed detection time. Keep several old generations. |
| 22 | [Cloudflare, 18 Nov 2025](https://blog.cloudflare.com/18-november-2025-outage/) | A permission change doubled a generated file, which passed a 200-feature limit. A Rust `unwrap()` panicked across the fleet. | Rust does not prevent this. Reject bad input and keep the old config. |
| 23 | [Cloudflare, 5 Dec 2025](https://blog.cloudflare.com/5-december-2025-outage/) | A kill switch sent through a channel with no gradual rollout hit an old bug. 28% of HTTP traffic, 25 minutes. | Emergency channels need staging too. |
| 24 | [Cloudflare, 20 Feb 2026](https://blog.cloudflare.com/cloudflare-outage-february-20-2026/) | A cleanup job sent `?pending_delete` with no value. The server returned all prefixes and the job began deleting them. About 1,100 withdrawn (25%). Stated as 6h07m, though its timeline gives 5h07m. | Typed queries plus a circuit breaker on mass deletion. |
| 25 | [Azure East US, 24 Apr 2026](https://azure.status.microsoft/en-us/status/history/?trackingId=5GP8-W0G) | Lock contention, failed failover, and slow rollback because replicas had to be rebuilt. Moved between zones. 11h52m. | Test rollback at largest-cell size. |
| 26 | [Railway, 19 May 2026](https://blog.railway.com/p/incident-report-may-19-2026-gcp-account-outage) | Google suspended its account. Cached routes expired and workloads on other clouds returned 404. About 8 hours. | A provider account is a single point of failure. |
| 27 | [Azure gateways, 30 Sep 2026](https://azure.status.microsoft/en-us/status/history/?trackingId=7Q30-010) | A paused OS rollout resumed all at once against a slowed control plane. Nodes were marked healthy before config loaded. 33 regions, 5h45m. | Resuming a pause is a new rollout. "Healthy" means configured. |
| 28 | [Azure Storage, 13 Dec 2026](https://azure.status.microsoft/en-us/status/history/) (preliminary) | An internal security scan crashed the host agent, and the platform took those servers offline. Many regions. 11 hours to 99.9% of data access, about 18.5 hours in full. | Agent death must not stop the workload by default. Scans are changes. |

**Infrastructure as code and AI agents**

| # | Incident | Mechanism and impact | Lesson |
|---|---|---|---|
| 29 | [DataTalks.Club, 26 Feb 2026](https://aishippingblog.com/p/how-i-dropped-our-production-database) | State was on another laptop, so Terraform saw nothing. An agent restored an old state file and ran `destroy`. VPC, database and automated snapshots gone. AWS restored a hidden snapshot after 24 hours. | State must not be a file. Backups must be outside the resource's lifecycle. |
| 30 | [PocketOS/Railway, Apr 2026](https://blog.railway.com/p/your-ai-wants-to-nuke-your-database) | An agent found an account-wide token and called `volumeDelete`. The API had no undo although the dashboard had 48 hours. Data was later recovered. | The same delete rules on every path. Narrow tokens. |

Also noted:
- An AWS Cost Explorer outage in December 2025 was attributed to Amazon's Kiro agent by the Financial Times. Amazon blamed [misconfigured access controls](https://www.theregister.com/2026/02/20/amazon_denies_kiro_agentic_ai_behind_outage/) [S][D].
- Snowflake's [backward-incompatible schema change](https://www.networkworld.com/article/4109595/snowflake-software-update-caused-13-hour-outage-across-10-regions-2.html) broke 10 of 23 regions for 13 hours on 16 Dec 2025.
- AWS's UAE region lost facilities in March 2026, and [w.media reports](https://w.media/?p=43565) some resources could not be recovered [S]. Region loss is a real planning case.

### Inferences
- Typed, ledgered commands (the user's idea) are well supported: incidents 11, 14, 16, 24 and 30 were all under-typed or unguarded commands.
- Global coupling hides in schedules, base images, shared accounts and shared schemas, not only in network links.

### Gaps
- No named-company postmortem found for a Terraform *provider* bug destroying production, or for a 2026 operator mass deletion. Both are plausible but undocumented in what I found.
- Azure's 13 December review is preliminary. The final version was due within about 14 days.

## 2. What design rules follow, and which must exist from the first commit?

### Takeaway
Build the deletion protocol, fenced writes, level-triggered reconciliation, cell identity, version compatibility and deterministic simulation first. They cannot be added later cheaply. Proofs, shuffle sharding and commercial simulation can wait.

### Cited Findings
- **Metastable failure.** A study of 21 public incidents found at least 4 of 15 major AWS outages in a decade were metastable. Retries sustained more than 50% of the studied cases, engineer error caused about 45% of triggers, and outages of 4–10 hours were most common — [OSDI 2022](https://www.usenix.org/system/files/osdi22-huang-lexiang.pdf).
- GitHub added retry budgets across services after its 7h47m outage on 17 Aug 2026 — [GitHub](https://blog.github.com/news-insights/company-news/the-august-17-outage-and-the-work-ahead/).
- **Constant work.** AWS Hyperplane nodes fetch and reprocess a full-size config on a fixed interval even if it is unchanged, so load does not spike and missed updates self-heal — [Builders' Library](https://builder.aws.com/content/3F05oqNtNUWxHJ5r6L6I2HrH4rI/reliability-constant-work-and-a-good-cup-of-coffee).
- **Static stability.** The system keeps working with what it already has when a dependency is impaired. Control planes have more moving parts and so are more likely to fail — [Builders' Library](https://builder.aws.com/content/3K9SiqiJ369TGkkGzqPM95BuYWI/static-stability-using-availability-zones).
- **Cells.** Each cell is independent and shares no state. The router should be the "thinnest possible layer" — [AWS Well-Architected](https://docs.aws.amazon.com/wellarchitected/latest/reducing-scope-of-impact-with-cell-based-architecture/what-is-a-cell-based-architecture.html).
- **Progressive rollout.** Typical AWS pipelines bake at least 1 hour after one box, 12 hours after the first regional wave and 2–4 hours after later waves — [Builders' Library](https://aws.amazon.com/builders-library/automating-safe-hands-off-deployments/).
- Cloudflare reported in May 2026 that most internal configuration now uses health-mediated rollout, with "fail stale" to the last good config — [Cloudflare](https://blog.cloudflare.com/code-orange-fail-small-complete/).
- **Controller testing.** Sieve found 46 bugs in ten controllers by perturbing their view of state — [OSDI 2022](https://www.usenix.org/system/files/osdi22-sun.pdf). Acto found 56 in eleven operators — [SOSP 2023](https://cs.cornell.edu/~legunsen/pubs/GuETAlActoSOSP23.pdf) [S].
- **Verified controllers.** Anvil (Rust, Verus) proves a controller eventually reaches and holds the desired state. Cost was about 2.5 person-months to build and verify each controller, with 4.5–7.4 lines of proof per line of code. Proof alone took about two months for the first and two weeks for later ones. The property would exclude 69% of bugs found by earlier testing tools — [OSDI 2024](https://www.usenix.org/system/files/osdi24-sun-xudong.pdf).
- **Deterministic simulation.** etcd ran 830 hours simulating 4.5 years and found a critical watch bug present in all stable releases — [etcd](https://etcd.io/blog/2025/autonomus_testing_with_antithesis/). TigerBeetle fuzzes continuously on 1,024 cores — [TigerBeetle](https://docs.tigerbeetle.com/concepts/safety/).
- **In Rust.** S2 found turmoil alone was not fully deterministic, because dependencies read time and randomness directly. It added MadSim-style libc overrides and a CI check that replays a seed and compares logs — [S2](https://s2.dev/blog/dst).
- **Webhooks.** Kubernetes documentation warns of self-deadlock and dependency loops and advises small timeouts — [Kubernetes](https://kubernetes.io/docs/concepts/cluster-administration/admission-webhooks-good-practices/).

### Inferences

**Design rules**

| Rule | From incidents | When |
|---|---|---|
| R1. Delete only on an explicit tombstone with resource ID, type and generation. Empty, missing, unreadable or errored input means "hold". | 5, 9, 17, 24, 29 | First commit |
| R2. Two-phase delete: mark, hold, then destroy. The hold depends on class (PROPOSED: 72 hours for stateful). Backups have a separate owner and credential. | 6, 16, 17, 29, 30 | First commit |
| R3. One deletion gate outside all controllers holds cloud delete rights and enforces budgets by count, percentage and class, per namespace, cell and account. It fails closed. | 5, 11, 24, 30 | First commit |
| R4. Fence every external write with a generation checked at commit, not at start. One owner per field. | 6, 20 | First commit |
| R5. Events are hints. Each controller must converge from a full listing alone. | 9, etcd bug | First commit |
| R6. Nodes and data planes keep running from local state with no time limit. Expiry raises an alarm, not a stop. Revocation is a separate, explicit signal. | 10, 26, 28 | First commit |
| R7. Every key carries a cell ID. No synchronous cross-cell call on a write path. | 8, 10, 18 | First commit |
| R8. All IO, time, randomness and task scheduling go through traits, so the real binary runs in simulation. Ban `unwrap` outside tests. | 20, 22 | First commit |
| R9. Definitions, policy, plugins, flags and kill switches roll out by cell, with bake longer than detection time. Keep N old generations. | 19, 21–23 | Before a second cell |
| R10. Retry budgets, jitter, priority queues and cold-start tests. Heartbeats and deletes of bad agents outrank everything else. | 10, 13, 15, 20 | Before production |
| R11. After an outage or pause, backlog re-enters as a new staged rollout with fresh plans, not a replay. | 20, 27 | Before production |
| R12. Commands show a computed blast radius. AI agents may propose, but the gate decides. | 14, 16, 29, 30 | With the command API |

**Order of assurance investment**
1. First commit: simulation harness, invariant checks, seed replay in CI.
2. Design phase: a model (TLA+ or P) of ledger commit, lease and fencing, and the delete protocol. Incident 20 is the type of race such a model targets.
3. Before generated controllers ship: an Acto/Sieve-style harness run on every controller, with an emulated cloud API.
4. Later: prove the *shared* reconcile kernel once with Verus. At weeks to months each, proofs cannot cover thousands of converted controllers.

**On the idea itself**
- "Fully streaming" suits transport and latency, not correctness. Use gRPC streams with resumable positions plus periodic full-state digests.
- "One system" should mean one API model over many small cells, never one shared store.
- Fail open for availability checks, fail closed for destruction. Google's "fail open" commitment must not be copied to deletes.

### Gaps
- No source quantifies how much deletion budgets reduce loss. Thresholds need tuning.
- Verified composition of several controllers is active research. I found no finished result.

## 3. What manages the manager, and how does it recover?

### Takeaway
Each cell must start from a signed binary, a local seed file and an off-site ledger copy, with no call to another cell, a cloud API or itself.

### Cited Findings
- Cloudflare's own access tools depended on its network, and its emergency path was limited to a few people. It broadened the path and ran drills — [Cloudflare](https://blog.cloudflare.com/code-orange-fail-small-complete/).
- Google posted its first status update about an hour late because the status system was also down — [Google](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW).
- Railway is now spreading database quorum so it survives the loss of a whole cloud — [Railway](https://blog.railway.com/p/incident-report-may-19-2026-gcp-account-outage).
- Nebius's August 2026 region loss was prolonged by in-region monitoring. It committed to a dependency-ordered cold start — [Nebius](https://nebius.com/blog/posts/incident-post-mortem-analysis-us-central1-service-disruption-on-august-19).
- 65% of surveyed organizations run some disconnected or air-gapped clusters — [Red Hat 2026](https://www.redhat.com/en/resources/state-of-kubernetes-fleet-management-ebook).

### Inferences (PROPOSED rules)
- **Dependency direction:** the platform may manage its own *non-critical* resources. Its ledger, identity root, DNS names and node images are managed by a small seed tool with its own state.
- **Break-glass:** offline-signed, time-limited credentials that work with identity, DNS and policy down. Every use is written to a local log and merged later. Test monthly.
- **Total loss:** rebuild from the off-site ledger in *observe-only* mode, match against a live cloud inventory, and allow writes only after a human approves the difference. A stale ledger plus eager reconcilers would repeat incident 29.
- **Exit path:** users can export state and operate resources by native tools if the platform is gone.
- **Provider suspension:** keep quorum and backups across at least two providers or accounts with separate billing.

### Gaps
- No published industry figure for control-plane rebuild time from backup.

## 4. Why do upgrades hurt, and how can they be boring?

### Takeaway
Evidence shows upgrades are under-automated and change-driven faults dominate. It does not show upgrades are the number one complaint.

### Cited Findings
- Cluster upgrades are fully automated at 13% of organizations, mostly automated at 42%, partly at 36% and manual at 8%. 76% see drift at least occasionally, and 79% link issues to configuration or change management. Survey of 785, March 2026 — [Red Hat](https://www.redhat.com/en/resources/state-of-kubernetes-fleet-management-ebook).
- The same survey ranks compliance (62%), consistent policy (61%) and provisioning (60%) as top challenges. "Upgrades, changes and drift" (44%) is second among areas expected to be strained.
- Cost is the top challenge (42%) in Spectro Cloud's May 2025 survey of 455 — [Spectro Cloud](https://www.spectrocloud.com/news/2025-state-of-production-kubernetes-report). Cultural change leads (47%) in CNCF's 2025 survey — [CNCF](https://www.cncf.io/wp-content/uploads/2026/01/CNCF_Annual_Survey_Report_final.pdf).
- Nearly 80% of production incidents trace to recent system changes, with median recovery above 50 minutes — [Komodor 2025](https://www.businesswire.com/news/home/20250917424603/en) [S], a vendor source.
- Only 3% of hosts run unsupported versions, and 19% are on extended support — [Datadog, Nov 2025](https://securitylabs.datadoghq.com/articles/a-2025-look-at-real-world-kubernetes-adoption/).
- A 2019 working-group survey found many users could not upgrade within nine months, so support grew to one year — [Kubernetes](https://kubernetes.io/blog/2020/08/31/kubernetes-1-19-feature-one-year-support/).
- Skew rules: API servers within one minor version, kubelets up to three older, no skipping minors, and no in-place minor kubelet upgrade — [Kubernetes](https://kubernetes.io/releases/version-skew-policy/).
- Since 1.32, components can emulate an older version, which separates the binary change from the behaviour change — [Kubernetes](https://kubernetes.io/docs/concepts/cluster-administration/compatibility-version/).

### Inferences (PROPOSED rules)
- Separate three steps: new binary in old-behaviour mode, then enable behaviour, then migrate stored data. The first two are reversible.
- Ledger format must be readable by versions N-2 to N+1, tested in simulation with mixed versions (incident 21 and Snowflake are mixed-version faults).
- Record the last reader of every field and API version. Refuse removal while a reader exists. That would have caught Reddit's label.
- Nodes accept a control plane up to 12 months newer. Definitions are never removed, only frozen.
- The platform upgrades itself by the same cell rollout that it offers to users.

### Gaps
- No trustworthy figure for engineer-hours per upgrade. Vendor blogs give estimates only.

## 5. What scale and SLOs should we design to?

### Takeaway
Design one cell for about 100,000 resources and 5,000 nodes, and an organization for at least 2 million resources over many cells. Extreme single clusters exist, but they needed replaced storage.

### Cited Findings

**Estate size**
- Average adopters run more than 20 clusters — [Spectro Cloud 2024](https://www.spectrocloud.com/blog/ten-essential-insights-into-the-state-of-kubernetes-in-the-enterprise-in-2024). The 2025 edition adds more than 1,000 nodes — [2025](https://spectrocloud.com/state-of-kubernetes-2025) [S].
- Air France-KLM grew from 4,000 to 7,200 Terraform workspaces in a year, for over 450 teams — [HashiCorp](https://hashicorp.com/en/blog/how-airfrance-klm-built-secure-automation-platform-global-scale-terraform-vault-ansible).
- Benchling had single workspaces above 4,000 resources — [HashiCorp](https://www.hashicorp.com/en/blog/how-benchling-saved-8000-hours-by-changing-how-it-used-terraform) [S].
- One SaaS runs 6,000 AWS accounts with 40 microservices in each active account, operated by three people — [AWS](https://aws.amazon.com/blogs/architecture/6000-aws-accounts-three-people-one-platform-lessons-learned/).

**Cluster limits**
- Upstream Kubernetes supports 5,000 nodes, 150,000 pods and 300,000 containers — [Kubernetes](https://kubernetes.io/docs/setup/best-practices/cluster-large/).
- EKS at 100,000 nodes held over 10 million objects in 32 GB of partitioned etcd, after replacing Raft with an internal journal and moving to in-memory storage — [AWS](https://aws.amazon.com/blogs/containers/under-the-hood-amazon-eks-ultra-scale-clusters/).
- GKE's experimental 130,000-node run held over 1 million objects and did 1,000 pods/s. Node leases alone needed 13,000 updates/s — [Google](https://cloud.google.com/blog/products/containers-kubernetes/how-we-built-a-130000-node-gke-cluster/).
- At 100,000 nodes, lease renewals were roughly 70% of writes in one October 2026 measurement — [The New Stack](https://thenewstack.io/scaling-kubernetes-control-planes/) [S].

**Service levels**
- Kubernetes objectives are p99 ≤1 s for single-object calls and ≤5 s for stateless pod start, excluding image pull — [SIG Scalability](https://github.com/kubernetes/community/blob/master/sig-scalability/slos/slos.md).
- EKS commits to 99.95% standard and 99.99% provisioned — [EKS SLA](https://aws.amazon.com/eks/sla/).

### Inferences

| Dimension (PROPOSED) | Per cell | Per organization |
|---|---|---|
| Managed cloud resources | 100k target, 250k tested | 2M target, 10M tested |
| Own nodes | 5k target, 10k tested | 50k |
| Namespaces, accounts | 10k, 500 | 100k, 10k |
| Durable commits | 2k/s sustained, 10k/s burst | Scales with cells |
| Largest blast radius of one change | One cell | ≤5% of resources in the first 24 hours |

| SLO (PROPOSED) | Target |
|---|---|
| Control API availability per cell | 99.95% at launch, 99.99% later |
| Data-plane effect of total control-plane loss | None. Tested for 7 days with nodes rebooted |
| Single-object commit; commit to node delivery | p99 ≤1 s; p99 ≤2 s |
| Drift detection | p95 ≤5 min with events; ≤24 h guaranteed by sweep |
| Ledger loss and cell rebuild | Zero in region, ≤1 min across regions; rebuild ≤1 h |
| Unintended deletion of stateful resources | Zero. Any event is top severity |

- Keep heartbeats and metrics out of the ledger. Record only state *transitions*. "Everything persisted" would spend most writes on liveness.
- With 6,000 accounts × 40 services, an estate passes 1 million resources easily (estimate).

### Gaps
- No current, credible count of cloud resources per enterprise. JupiterOne's 2022 figure of 165,000 assets mixes devices and users [S].
- No published change rate per resource. Measure it from design partners' audit logs.

## 6. Can drift be found without polling?

### Takeaway
Mostly, but every provider feed has gaps. Use three layers: events in minutes, bulk inventory in hours, and a full sweep daily.

### Cited Findings

| API | Default limit (burst, then per second) |
|---|---|
| [EC2](https://docs.aws.amazon.com/ec2/latest/devguide/ec2-api-throttling.html), per account and region, per action | Reads 100, 20/s. Unfiltered lists 50, 10/s. Writes 50, 5/s. VPC endpoints 4, 0.3/s |
| [EC2](https://docs.aws.amazon.com/ec2/latest/devguide/ec2-api-throttling.html) instances | Terminate 1,000, 20/s. Start or run 1,000, 2/s (temporary raises possible) |
| [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/request-limits-and-throttling), per subscription, principal and region | Reads 250, 25/s. Writes 200, 10/s. Deletes 200, 10/s. All principals together: 15× |
| [Google Compute](https://docs.cloud.google.com/compute/api-quota) | Per minute, by project and region. Default numbers are only in the console |

| Feed | Latency and gaps |
|---|---|
| AWS CloudTrail | About 5 minutes on average, [not guaranteed](https://docs.aws.amazon.com/awscloudtrail/latest/userguide/get-and-view-cloudtrail-log-files.html); [unordered](https://docs.aws.amazon.com/awscloudtrail/latest/userguide/cloudtrail-concepts.html) |
| AWS EventBridge | CloudTrail-sourced events are [best effort](https://docs.aws.amazon.com/eventbridge/latest/ref/events-ref-apigateway.html), so some [might not be delivered](https://docs.aws.amazon.com/eventbridge/latest/ref/event-delivery-level.html) |
| AWS Config | Soon after change, [best effort](https://docs.aws.amazon.com/config/latest/developerguide/faq.html). [$0.003](https://aws.amazon.com/config/pricing/) per recorded item. [10,000 accounts](https://docs.aws.amazon.com/config/latest/developerguide/configlimits.html) per aggregator |
| Azure Activity Log | [3–20 minutes](https://learn.microsoft.com/en-us/azure/azure-monitor/platform/activity-log). Management-group export misses some provider events |
| Azure Resource Graph | Notifications [plus a regular full scan](https://learn.microsoft.com/en-us/azure/governance/resource-graph/overview). [14 days](https://learn.microsoft.com/en-us/azure/governance/resource-graph/changes/resource-graph-changes) of changes, control plane only |
| Azure Event Grid | At least once, [may be out of order](https://learn.microsoft.com/en-us/azure/event-grid/namespace-delivery-retry) [S] |
| Google Asset Inventory | [Not real time](https://docs.cloud.google.com/asset-inventory/docs/overview); warns of drops, lag and reordering. [200 feeds](https://docs.cloud.google.com/asset-inventory/docs/monitoring-asset-changes) per parent |
| Google Admin Activity logs | [Cannot be disabled](https://docs.cloud.google.com/logging/docs/audit) [S]. No latency guarantee found |

- Existing tools recheck slowly: AWS's own Kubernetes controllers every [10 hours](https://aws-controllers-k8s.github.io/community/docs/user-docs/drift-recovery/), Upbound's GCP provider about every [10 minutes](https://help.upbound.io/articles/9922842107-understanding-gcp-provider-reconcile-rates-and-api-call-volume) [S].
- 48% of teams make out-of-band production changes several times a week, about 1 in 5 have no drift process, and 7% fix drift within an hour — [Firefly, Oct 2026](https://www.firefly.ai/blog/the-agentic-era-widened-iacs-maturity-gap-our-2026-research-proves-it), a vendor source.

### Inferences
- One GET per resource for 100,000 resources takes about 83 minutes at EC2's 20/s and 67 minutes at Azure's 25/s, using the whole budget. One million resources every 5 minutes would need about 3,300 calls/s.
- A shared quota manager is a core component. Its key is (account, region, principal, action). Reserve about 30% for humans and emergencies (PROPOSED).
- Recovery is quota-bound: 10,000 writes need about 33 minutes on one EC2 action and 16 on Azure. 1,000 VPC endpoints need about 55 minutes.
- Drift found is not drift fixed. Default to report, then auto-correct by class, because emergency manual fixes are often deliberate.

### Gaps
- Real delivery loss rates are unpublished. Measure with canary resources changed on a schedule.
- Per-service limits outside compute vary widely and need to be captured per resource type during provider conversion.
