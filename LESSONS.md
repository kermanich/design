# Lessons from the throwaway prototype

2026-12-19. Code is in [`prototype/`](prototype/), raw output in [`prototype/RESULTS.md`](prototype/RESULTS.md). None of the code is meant to be kept.

## What was and was not tested

The prototype is about 900 lines: a simulated cloud with injected crashes, real Git on local repositories, AWS's real type models, the real Terraform AWS provider source, 20 real Helm charts, and Haiku on real provider files.

| # | Assumption | Verdict |
|---|---|---|
| A1 | Writing intent first avoids orphans and duplicates | **Holds in simulation**, with the additions in section 1 |
| A2 | Leases make overlapping engines harmless | **Wrong reason.** Intent does that; leases added nothing to safety here |
| A3 | Cloud models are good enough to plan from | **Mostly.** 91% agreement with Terraform on replacement |
| A4 | The plan usually matches what happens | **Not tested.** Needs a real cloud account |
| A5 | One branch with pins can feed many installations | **Holds**, after fixing a flaw that would have duplicated databases |
| A6 | Git can carry workflow state for 200 installations | **The method holds, one repository does not** |
| A7 | Controller and workflow split works for rollouts | **Holds**, with the rules in section 7 |
| A8 | Thousands of types and 100,000 resources fit in a small process | **Holds easily** |
| A9 | Helm charts translate | **Applications yes, Kubernetes add-ons no** |
| A10 | Haiku can extract provider behaviour | **Holds on six files.** Cheaper than assumed |

**Not touched at all:** a real cloud, GitHub or GitLab themselves, nodes and containers, replicated storage, signatures, policies, moving namespaces, WebAssembly hooks, and how people find the pull request plan. Simulated results show that the logic is sound under the faults I thought of. They do not show that AWS behaves like my simulation.

## 1. Writing intent first is what keeps resources safe

200,000 simulated resources, 182,277 engine crashes and 135,584 freezes: no orphan, no duplicate, no wrong delete (`proto core 5000`). Then each protection was removed in turn (80,000 resources each):

| Removed | What went wrong |
|---|---|
| Nothing | 0 |
| Intent record | 5,410 duplicates, 6,103 orphans |
| Intent record and the periodic sweep | 16,320 duplicates, 18,568 orphans |
| Waiting before believing "not found", and the sweep | 1,787 duplicates, 2,150 orphans |
| Only the sweep | 69 duplicates, 84 orphans |
| Fresh names for every replacement | 3,182 deletes hit the new resource instead of the old one |
| Asking before recreating vanished data | 2,073 databases silently replaced by empty ones |
| Leases and the rising number | 0 |

- **Reuse the same token on retry.** The Terraform AWS provider makes a new random one for each create (`ec2_instance.go:1216`), so it cannot recognise its own half-finished create after a crash.
- **"Not found" is only believable after a wait** of the longest call plus the listing delay. Freezes can exceed any limit, so a periodic listing by owner tag is still needed.
- **Never reuse a name.** RDS instances and S3 buckets are deleted by name, so a late delete hits whatever has that name now.
- **"Missing never means delete" was half a rule.** Missing must not mean *recreate* either when the resource held data.
- **Leases are for efficiency and for commands that cannot be repeated**, such as failover or reboot. The simulation had none of those, so leases stay, with a different justification. Config Connector's own lease code says "the last writer will win" (`pkg/lease/leaser/leaser.go`, commit `c49d1c6776b2`).

**345 of 1,861 AWS types (19%) have no safe way to retry a create**: we cannot choose their identifier or tag them while creating. Cloud Control accepts a retry token for every create and keeps it for 36 hours, so these types should go through Cloud Control. Where no token exists, an unclear result has to stop and ask.

## 2. The deletion gate must watch cloud calls, not resources

- When an RDS instance is deleted, the Terraform provider may **switch off deletion protection by itself** and try again (`rds/instance.go:2512-2545`). It does so when the configuration no longer asks for protection and `apply_immediately` is set.
- Deleting an ElastiCache group takes no final backup unless one was named. Deleting a member of a global group also deletes its parameter group.
- Importing an RDS instance or cluster sets "skip the final snapshot" (`rds/instance.go:2572`, `rds/cluster.go:1992`). Adopting a database quietly removes a safety net.

A gate that asks "may this resource be deleted?" misses all three. It has to see each outgoing call and know what that call can destroy.

## 3. "Undeclared means it loses data" needs a list on day one

The cloud models do not say which types hold data. With version 1's rule, deleting any of 1,861 types would need a signature, and people would learn to sign without reading.

Haiku sorted all of them: 104 lose data, 99 unsure, 1,658 safe. It missed none of the 27 types on a known list (22 yes, 5 unsure). In the "safe" group I still found at least three I consider wrong: `CloudFront::KeyValueStore`, `Forecast::Dataset`, `SCN::Dataset`. So it is a good first draft, and a person has to review the list before it protects anything.

## 4. Planning from cloud models works, with known holes

1,861 of 1,957 types can be managed through the uniform API. Of their 12,461 settable top-level properties:

| | Share |
|---|---|
| Certain: update in place or replace | 98% |
| May replace, depending on circumstances | 1%, but 16 of them are on RDS instances, including `MultiAZ` and `BackupRetentionPeriod` |
| Cannot be read back, so drift is invisible | 9%, spread over 27% of types |
| Rewritten by the cloud (for example lower-cased) | 2% |

- **"May replace" must not become "asks for a signature".** Otherwise changing backup retention on a database would. Cloud Control refuses an update that would need a replacement and never replaces by itself, so the engine can try in place and stop if refused.
- **Against Terraform** (3,513 arguments of 775 types): 91% agree, 2% "depends". In 5% only Terraform replaces, for example `aws_ebs_volume.encrypted`; a generic plan would promise an update that fails. In 3% only the cloud model replaces, for example the topic of `aws_neptune_event_subscription`; that is the costly direction, a needless replacement.
- The comparison matches names automatically and reads the provider's static rules only, so treat the percentages as approximate.

## 5. GitOps: the model works, forgetting is dangerous

Working as designed: an unrelated commit or an edited package plans nothing, broken files hold, wrong pins hold, renames move, rewritten history stops, and a second repository cannot take a namespace it was not given.

Found on the way:
- **Emptying a repository and then reverting created everything twice**, including the database. "Detach" had forgotten the resources. They must be remembered by ID, so that a revert reattaches them, and a namespace with detached resources must refuse a new owner.
- **People copy a folder to start a new target, ID included.** The copy must be refused while the original keeps working.
- **If `target.yaml` itself is broken, nobody knows whose it is**, so every installation reports it. The pull request check has to stop this before merge.

## 6. Git can carry global rollouts, but not through one repository

- The method works: 2 and 5 homes fought over 200 steps, and each step was decided exactly once. A second home took over a dead one mid-rollout, and a bad version stopped at its group.
- **GitHub recommends at most 6 pushes a minute and 15 reads a second per repository, and one merged pull request a minute.** 200 installations reporting twice need 400 pushes: **67 minutes for one wave**. My local server took 5.6 seconds.
- GitHub also limits content creation to 80 a minute and 500 an hour. 200 installations must not each comment on a pull request; one has to collect the plans and post a single comment.

## 7. Rollouts: the traps are in the checks

Out of 1,000 simulated services, with random bad versions and crashes:

| Missing rule | Result |
|---|---|
| None | 0 end on a bad version |
| "No data" counts as healthy | 251 end on a bad version. A version that never starts has no errors |
| No watch after reaching 100% | 135 end on a bad version |
| A new rollout ends the watch on the previous one | 6 end on a bad version. My first design had this flaw |
| A failed version is not marked rejected | about 420 retries of known bad versions per service in two simulated hours |
| No deadline for progress | 23 hang |
| The number of copies is part of the version | 46% more rollouts, for nothing |

So a version becomes "stable" only after its watch period, and until then the previous stable version stays the one to go back to.

## 8. Size is not the problem

- Essentials of 1,957 types: 6.5 MiB (the raw models would take 86 MiB).
- 100,000 resources: 314 MiB of data, a 514 MiB file, and **3.3 MiB of memory** in a fresh process that finds its due timers in 5 ms.
- Comparing all 100,000 with their last seen state: 0.6 s on one core. Cloud read limits will be the bottleneck, not our side.
- **Durable writes need grouping:** 212 a second one by one, 5,121 in groups of 50, on this Mac, on one machine without replication.

## 9. Helm: applications translate, Kubernetes add-ons do not

17 of 20 charts render with default settings. Of those:
- **7 translate:** gitea, grafana, harbor, nextcloud, podinfo, postgresql, redis.
- **5 partly,** because some programs call the Kubernetes API: airflow, argo-cd, external-secrets, kube-prometheus-stack, prometheus.
- **5 need Kubernetes:** cert-manager, ingress-nginx, jenkins, metrics-server, vault. Most of these do a job kermanich has to do itself, such as certificates, ingress and metrics.

"Translates" means no program calls the Kubernetes API. I did not run the results.

- **8 of 17 charts render differently each time.** Seven of them generate passwords or keys; harbor even generates a private TLS key. Rendering before the commit would change them on every run **and put those secrets into Git**.
- Needed most often: stable names and ordered start (9 charts), hook jobs (5), a program's own name and address as variables (5), and Kubernetes-style DNS names written into settings (4).

## 10. Conversion: cheap to read, expensive to prove

- Haiku extracted every waiter, retry and forced replacement from six provider files: **85 of 85 correct, with exact line numbers, none invented.**
- A 40-line syntax-tree scanner found the same 85 without AI. Use the scanner for plain facts and as a completeness check, and Haiku for behaviour.
- Haiku described four delete paths. Everything I checked against the code was right, and it noticed a real upstream bug: `rds/instance.go:2538` reports the wrong error.
- All 1,752 resource files are 26 MB, roughly 8–10 million tokens. One Haiku pass costs a few dollars at list price, so version 1's $10,000–100,000 was far too high for extraction. The cost sits in hand-written hooks and in creating real resources to verify the result, which I cannot estimate yet.
- Six well-kept AWS files are a small sample. Azure, Google and messy services are untested.

## 11. Later measurements (same day, after version 2)

Small benchmarks on one Mac, without replication. Code is in `prototype/later/`.

- **1 million resources:** 3.1 GiB of data, a 6 GiB file, about 5 MiB of memory at rest, due timers found in 5 ms, a full check in 6.3 s on one core.
- **Placing 1 million copies on 50,000 nodes** took about 1 second with simple rules, sampling 100 fitting nodes each. Looking at every node managed 13,000 placements a second. Eight schedulers at once had 0.06% conflicts. The cluster was only 27% full, and spreading rules were not modelled. Durable writes, not placement, are the limit.
- **Selecting from 200,000 objects:** 735 ms when sent to a controller as JSON, 557 ms inside the store as JSON, 20 ms with compact rows, 27 ms in a WebAssembly sandbox with a step limit. The format matters more than the place. A sandbox takes 12 microseconds to start.
