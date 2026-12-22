# kermanich: the idea

**Status:** version 5, 2026-12-20. Version 2 corrected the idea after a throwaway prototype; version 3 added production without a cloud, base resources, and the storage and scale design; version 4 uses OpenBao for secrets and signing. [`LESSONS.md`](LESSONS.md) says what was tested and what was not, [`research/`](research/) holds the sourced evidence, and [`base-resources/`](base-resources/) designs each base resource. Version 5 puts cloud classes before production without a cloud, and says what can be replaced and what cannot. Points marked **(v2)** to **(v5)** are newer than the first agreement. Component specs come next.

## 1. What it is

One typed API for everything a company runs: cloud resources, its own nodes, and the workloads on them. It takes over the job of Terraform Enterprise first, and the job of Kubernetes clusters second. **(v3)** It must run production with a cloud, without one, or across both.

You declare resources in a tree of namespaces. Controllers keep them true. Every change is planned before it happens, normally in a pull request, and every change is recorded.

What it does that is badly served today:
- **A reliable plan on a system that runs continuously.** Terraform plans but does not keep watching. Crossplane keeps watching, and its request for a plan has been open since 2020.
- **Typed operations for day 1, day 2 and day 3**, not only create and delete.
- **Global rollouts** over many installations from one Git branch, without a central controller.
- **A lasting record** of who changed what and why, including changes that controllers make on their own.

It replaces the earlier seabryz design and takes over its plan, approval and deletion-safety ideas.

### Non-goals
- A Kubernetes API. Not served, not required, not emulated.
- Running Terraform providers, CSI drivers or CNI plugins in the product.
- A CI system or a general workflow language.
- **(v3)** Rate limits, quotas or job queues for applications inside the core. Work that is already running must never need the control plane's permission to continue.
- Hiding the differences between clouds.

## 2. Terms

| Term | Meaning |
|---|---|
| **Organisation** | Everything you run. One root repository, many installations |
| **Installation** | One kermanich control plane with its own API, identity key and state, such as `eu-prod` |
| **Cell** | A slice of an installation with its own storage, so a fault stays contained. A small installation has one |
| **Node** | A machine that runs workloads. Belongs to one cell. Never reads Git |
| **Namespace** | A place in the tree. Has a permanent ID; its path is only a label |
| **Resource** | A typed object with a spec (what should be) and a status (what is) |
| **Target** | A Git folder applied to one namespace on one installation. The unit of plan, rollout and rollback |
| **Package** | Shared configuration that targets pin to a commit |
| **Base resource** | A type that works on our own nodes and in clouds, defined by a protocol that programs already speak |
| **Class** | Data that picks the implementation of a base resource for a namespace |
| **Add-on (v3)** | Support for one cloud or one self-hosted system, installed by one pinned line: a controller, its types and classes, and the services it needs |
| **Engine** | The process that runs controllers for one cloud or provider family |
| **Operation** | One run of a command, stored as a resource |
| **Workflow** | A graph of steps stored as data. Each run is a resource |

In one sentence: **resources say what should exist, operations say what is being done, and the audit log says what happened.**

## 3. Rules that everything follows

1. **Missing never means delete.** Empty, unreadable or failed input means "hold". A delete needs an explicit order.
   **(v2)** It does not mean recreate either: if a resource that held data vanishes, kermanich confirms it and asks, instead of making an empty one.
2. **Plan is a required, side-effect-free method of every controller.**
3. **Observed state is the truth.** Events and streams only make it faster to notice a change.
4. **Intent is written down before every external call**, so a crash cannot orphan anything. **(v2)** This is what makes crashes and overlapping engines safe. Section 13 has the full procedure.
5. **One owner per resource, one writer per field.**
6. **Only losing data and adding trust need a signed approval.** Everything else deploys on merge.
7. **Everything already running keeps running** when the control plane, Git or a neighbour is down, with no time limit.
8. **No change reaches everything at once.** Shared things are pinned and roll out in groups.
9. **The whole system runs in a deterministic simulator** that injects crashes, lost events and races, from the first commit.

## 4. Resource model

### Types
- **Concrete resources are the base.** `AWSAuroraCluster` is complete, typed, importable and useful alone.
- **Traits** describe shared behaviour that consumers need: "has a SQL endpoint", "can be restored", "can run two versions side by side". Consumers reference a trait, not a product.
- **(v3) Base resources** such as `Service`, `Postgres` or `Bucket` are a short list on top of the concrete types. A **class** picks the implementation: our own nodes or a cloud's managed version. A class is data, not a third level of types. Section 11 has the rules.
- **Cloud parameters sit in the same object, as a typed block.** Keys, subnets and storage type are often fixed at creation, so a separately attached extension that arrives later would force a replacement.
- **Attached sub-resources** are for things with their own owner and lifetime: locks, access grants, backup policies, alarms.
- The portable part stays small. Only about ten Postgres fields mean the same thing everywhere. Field tiers follow Gateway API: core, extended (typed, must be supported or rejected), and provider-only. No string maps.

Why this order: Crossplane and Pulumi both shipped vendor-defined portable types and withdrew them ([notes](research/prior_unified_control_planes.md)).

### Definitions
- A definition is an immutable, versioned package. Binding it to a namespace makes it available to the whole subtree.
- A child cannot redefine a type its parent provides. A type's identity includes its publisher.
- A definition with existing resources cannot be removed.

### The namespace tree
- One parent each, permanent IDs, about eight levels at most. Moving a namespace is a planned change, because it changes access and policy.
- Attached things merge by fixed rules:

| Kind | Examples | Rule down the tree |
|---|---|---|
| Grant | roles, permission to use credentials | adds up |
| Guardrail | forbidden actions, regions, limits | children can only tighten |
| Default | tags, sizes, maintenance windows | nearest wins, unless marked enforced |
| Budget | spend, object counts, API calls | every ancestor's limit applies |

### Commands
Few, and each declares its effect on the spec:

| Effect | Examples |
|---|---|
| Changes the spec; normal reconciling does the work | scale, resize, upgrade |
| Acts, and changes only status | failover, restart, back up now, rotate |
| Creates a new resource and proposes a cutover | restore, clone, migrate |
| Holds a temporary claim that expires | drain, pause, freeze |
| Opens a session | exec, port-forward |

Running a command creates an **operation**: input, plan, signature if needed, progress, result. Operations on one resource run one at a time. **(v3)** Runs of a `Job` are the exception: they are their own small rows and may overlap.

### Audit log
Written in the same transaction as the change, so it cannot miss one. Holds who, what, why, before and after, for people, agents and controllers. Moved to cheap storage and kept for years. It is not the source of truth. Tamper-proofing is a later option.

## 5. Operations it must cover

| Day | Goal | Operations |
|---|---|---|
| 1 | Get it running | bootstrap kermanich itself, create environments, adopt what already exists |
| 2 | Keep it running | scale, deploy, patch, upgrade, rotate secrets, back up, restore, fail over, drain, fix drift, debug, repair stuck operations |
| 3 | Change or end it | move engine, region or cloud; recover from a disaster; retire API versions; decommission with proof of deletion; export audit evidence |

A resource type is finished only when its day 1, 2 and 3 operations work. Worst served today, so worth doing first: adoption, restore with cutover, upgrades, drain, tested disaster recovery, provider migration.

## 6. GitOps

Git is built in, with one standard shape. It has three roles:

| Repository | Says | Who changes it |
|---|---|---|
| **Root** (one) | who exists and who is trusted | people, with signatures to add trust |
| **Configuration** (one or many) | what should exist | people and pull requests from kermanich |
| **State** (one per rollout group, v2) | what is happening | installations only |

### Configuration
- **One branch.** `main` is the only intent. No environment branches.
- A **target** is a repository plus a folder. Its `target.yaml` names the installation and namespace. Subfolders are child namespaces, each with a permanent ID, so a rename is a move. **(v2)** A copied folder that still carries the old ID is refused, and the original keeps working.
- A **package** is shared configuration. Targets pin it to a commit on `main`, in the same repository or another. Editing a package changes nothing until a target raises its pin.
- **The commit fully decides what is applied:** target files merged with pinned packages, as typed data. No code and no lookups run at sync time. Generators run before the commit and their output is committed.

```
packages/shop/               shared, reached only through a pin
targets/dev/target.yaml      installation eu-dev,  namespace /shop, shop pinned to a1b2c3
targets/prod-eu/target.yaml  installation eu-prod, namespace /shop, shop pinned to 9f8e7d
targets/prod-us/target.yaml  installation us-prod, namespace /shop, shop pinned to 9f8e7d
```

- Monorepo and many repositories follow the same rules. A plan depends only on its target's own inputs, so unrelated commits neither trigger it nor make it stale.
- A change across repositories is several merges. A reference to something that does not exist yet waits, and says what for.
- Two sources can never own the same namespace.

### Many installations from one source
- **Both sides must agree.** The target names its installation, and the installation trusts that repository and folder.
- Cloud resources are tagged with their owner where possible, and others refuse to touch them.
- Each installation plans its own targets: "plans received: 11 of 12". **(v2)** One of them collects the plans and posts a single comment, because Git hosts limit how many comments can be created per minute and hour.
- Many similar sites use a `TargetSet`: a list in groups, each group with its own pin.
- Installations may run different kermanich versions. The pull request fails if one cannot read the files.

### Root repository
- Small, rarely changed, no application configuration: installations and their public keys, sources and what they may use, signers, shared policies, global workflows.
- **It declares, it does not control.** If it is down, nothing stops.
- **Adding trust needs signatures**, two by default, one for a solo setup. Otherwise anyone who can merge could make themselves a signer.
- Adding rights is slow and goes group by group. Removing them is immediate.
- Removing an installation or source deletes nothing. It only stops changes.
- In a small setup the root is a folder in the monorepo, with the same signature rule.

### Safety
- Only commits that follow the last applied one are accepted. Rewritten history stops sync and raises an alarm.
- Removing one resource is a delete shown in the plan. Removing a whole target only detaches it. Destroying a target takes an explicit `retire` first.
- **(v2)** Detached resources are remembered by ID. Bringing the folder back reattaches them, and nothing else may take over that namespace until they are adopted or retired. Otherwise a mistake followed by a revert would create a second database.
- **(v2)** A pull request with an unreadable `target.yaml` must fail its check, because after the merge no installation can tell whose file it is.
- One canonical file format with a formatter, because kermanich writes files too: adoption, accepted drift, promotion.
- Git holds intent only. Secrets appear as references.
- A direct change to a Git-owned field becomes a pull request or a recorded, expiring override.

## 7. The plan

- **The live system computes it, not CI**, with the same code that applies it, on a fresh read of every resource the change touches.
- It shows creates, updates, restarts, replacements and deletes, their order, downtime, policy and quota failures, affected dependents, and possible data loss.
- It uses the cloud's own dry run where there is one.
- Every line is marked **exact**, **estimated**, or **unknown until** another resource exists.
- **(v2)** "May need a replacement" is planned as "change in place, stop if the cloud refuses". kermanich never turns it into a replacement by itself, so changing backup retention on a database does not ask for a signature.
- **(v2)** Fields the cloud never returns, such as passwords, are marked "cannot be checked". 27% of AWS types have at least one.
- **(v2)** Replacement rules that come only from the cloud's model are marked as unverified. They disagree with the Terraform provider in roughly 8% of arguments.
- It refreshes when the branch or live state changes, and runs again at merge. The pull request then shows what really happened next to what was planned.
- If the plan at merge is worse than the one shown, it deploys and reports the difference, except for a replacement or delete nobody saw. That waits for a person to confirm.
- Planning has read-only credentials and never prints secrets.

## 8. Signed approval

**Everything deploys on merge, except two things that need a signature:**
1. **Data can be lost:** deleting or replacing a database, bucket, volume or encryption key; deleting backups or shortening retention; restoring over data; a failover that may drop recent writes; switching off backups or deletion protection.
2. **Trust is added** in the root repository, because that would be a way around the first rule.

- Each type declares which operations lose data. Anything undeclared counts as losing data.
- **(v2)** The cloud models do not contain this, so a list reviewed by a person ships with each engine. Without it, deleting any of 1,861 AWS types would need a signature and signing would become a habit.
- A person signs with a passkey or hardware key. The signature covers the exact resources, plan and installation, and it expires. A pull request approval does not count, and AI agents cannot sign.
- One deletion gate, outside all controllers, checks it on every route: merge, command, drift fix, controller upgrade. **(v2)** It judges every outgoing cloud call, not only resource deletes, because provider logic can switch off deletion protection or skip the last backup on its way to a delete. It also stops unusually large deletes until the limit is raised in Git.
- Without a signature only that step and its dependents wait.
- A signed delete still takes a final backup by default. **(v2)** Adopted resources get the same default, unlike in Terraform.

## 9. Workflows

- A workflow is a graph of steps stored as data. The steps are fixed: raise a pin, run an operation, check health or a metric, wait, ask a person, run a container job, call another workflow, repeat over a group.
- **It never replaces desired state.** It decides when and in what order things change.
- A run keeps the definition it started with and continues from its last finished step after a crash.
- `Promotion` is a built-in workflow that raises pins group by group.

### Service rollouts
- **The controller keeps a service steady; the workflow moves it between versions.** A service holds a version split such as 90% v1 and 10% v2. The controller makes it true and heals both. The workflow only writes the split.
- Every rollout is a run, even a plain rolling update with one step. **(v2)** A newer version replaces the run and starts again at the first step, next to the last stable version.
- If checks fail, the service goes back, the new version is marked rejected, and a revert pull request opens.
- **(v2)** Four rules for checks: no data is not healthy; every step has a deadline; a version counts as stable only after a watch period at 100%; a newer rollout does not end that watch, so the way back is always a proven version.
- **(v2)** The number of copies is not part of the version, so scaling never starts a rollout.
- A configuration or secret change is a new version too.
- The same workflow works for anything with the "two versions side by side" trait: our services, Lambda aliases, Cloud Run.

### Across installations
- Each run has one **home** that keeps its state. Every other installation runs its own part with its own credentials, policies and limits. The home asks and never reaches in.
- **The state repository carries it.** One branch per installation, written only by that installation: what runs, whether it is healthy, results of requested steps. One branch per run, written only by its home: plan, current step, numbered requests.
- Commits are signed by their installation. They hold current state, not events. No heartbeats, metrics, logs or secrets.
- **(v2) One state repository is not enough for many installations.** GitHub recommends at most 6 pushes a minute per repository, so 200 installations reporting twice would need 67 minutes. Each rollout group gets its own repository, and installations push only the final result of a requested step.
- **(v2)** Above roughly 20 installations per group, use a Git server of your own. Object storage with conditional writes could replace Git behind the same interface; that is an open decision.
- **Git settles who is in charge.** A push succeeds only if the branch has not moved, so two homes cannot both advance a run, and takeover can be automatic while Git is reachable. If Git is down, continuing takes a person's decision.
- Direct links between installations are an optional shortcut where seconds matter. The step is still recorded in Git first.
- **No answer means unknown, not failed.** Nothing is atomic across installations; each step declares stop, go back or continue.
- A disaster recovery workflow must have its home outside the region it recovers.

## 10. Engines and types

- **Types come from the clouds' own models:** CloudFormation and Smithy, Azure Resource Manager types, Google's API models. Terraform schemas leave out replacement rules, defaults and waiters.
- **One engine per cloud, with types as loadable data.** Not one controller per type. Custom hooks run as WebAssembly.
- **Breadth from a generic engine** on uniform APIs: AWS Cloud Control (1,861 usable types of 1,957) and Azure Resource Manager (3,575 types) first. **Depth from converted behaviour**, starting with the most used types.
- **Conversion pipeline (v2):**
  1. Import types from the cloud models, without AI.
  2. A syntax-tree scanner extracts plain facts from provider source: waiters, retries, forced replacements. No AI is needed.
  3. Haiku describes behaviour, such as the exact steps of a delete, with file and line for every statement. The scanner checks that nothing was left out.
  4. A generator writes the Rust. Sonnet or Opus write the hard remainder as hooks.
  5. Check against the original provider, which runs only in our test pipeline: same plan, same writes, zero writes on adoption.
- **Visible maturity per type:** generic, then verified. Plans say which one they rely on.
- A type that is not covered stays in Terraform and is only read.
- **(v2) Each type states how a create can be retried safely:** by retry token, by a name we choose, by owner tag, or not at all. 19% of AWS types have only the last option on their own API, so they go through Cloud Control, which accepts a token for every create.

### Add-ons (v3)
**The core knows no cloud and no storage system.** AWS is an add-on, and so is "Postgres on your own machines". Both use the same interface, so production without a cloud is a choice of add-ons and not another product.

- **An add-on contains** a controller (an engine), its types and classes, and, where needed, services that it runs. One pinned line in the root repository installs it. After that, namespaces can choose its classes.
- **Removing an add-on deletes nothing.** Its resources are remembered and stay as they are.
- **The core keeps only** the store, the courier with OpenBao beside it **(v4)**, the node agent and the node network, the contracts of the base resources, their `dev` classes, and an `external` class. `external` points to something you already run, such as an S3 address or a Postgres server. It makes production without a cloud possible before any storage add-on exists.

**An add-on's services run inside the cluster**, as ordinary `StatefulService` or `Service` objects, under four rules:
1. Nothing the core needs in order to start may run there: not the store, OpenBao, node agent or node network.
2. Its images come with the installation bundle and stay on the nodes, so it starts without a registry.
3. Its controller runs beside the core, not in the cluster, so it can still repair a cluster whose storage is broken.
4. With the controller down, its services keep working, including failover.

**The interface** is the most important thing to get right. An add-on must: declare its types, classes and promises; plan without side effects; act through the safe procedure of section 13; turn `access` into real permissions; deliver connections; answer the health question; move data in and out; and list which operations lose data. One set of conformance tests applies to all add-ons.

**The test of the design:** build AWS and self-hosted `Postgres` as the first two. If either needs a private door into the core, the interface is wrong.

### One built-in, or replaceable (v5)
**Plumbing exists once and is not pluggable.** Encryption between machines, the node network, names, the way in from outside, rollouts, GitOps and policy are one built-in system, tested together. There is no choice of service meshes, network plugins or ingress controllers. Each choice of that kind multiplies what has to be tested.

| What | How it can be changed |
|---|---|
| Network, encryption, names, ingress, rollout, GitOps, policy | not at all: settings, but one implementation |
| Databases, volumes, buckets, queues, clouds, DNS services, certificate authorities | add-ons behind one contract, chosen by class |
| Metrics, logs, traces, login, image scanning | standard protocols outwards: OpenTelemetry, Prometheus, OpenID Connect, OCI |
| A team's own abstractions | own types, as packages |

What this costs: somebody who needs a feature of one particular mesh cannot have it. We accept that.

## 11. Base resources and Kubernetes compatibility

### Base resources (v3)
Kubernetes gave the industry portable words for compute and networking: Pod, Service, Ingress. Since then databases, caches, object storage and event logs have settled on shared protocols too. Base resources cover both, and each one has its own design in [`base-resources/`](base-resources/).

- **The contract is a protocol, never a product or a cloud setting.** Crossplane's portable types wrapped cloud settings and were withdrawn. Products also disappear: MinIO was archived and ingress-nginx retired, while the S3 API and HTTP stayed.
- **Four tests for a candidate:** a protocol programs already speak, a healthy open-source implementation, managed versions in at least two clouds, and a known way to move the data.
- **The class is chosen per namespace.** The same file runs as one container on a laptop and as a managed service in production. No annotations: cloud-specific settings go into the typed block inside the object.
- **Classes state promises**, such as "survives losing a machine" or "can be restored to any second of the last 7 days". A resource can require promises, and the plan fails when the class cannot keep them.
- **Programs connect to a name that kermanich owns**, with credentials it delivers. That is what makes a later swap possible.
- **Swapping the class depends on the data.** `Service` and `Route` swap live, `Cache` starts empty, `Queue` is drained, and `Postgres`, `Bucket` and `Stream` become a planned migration: copy, catch up, short write pause, switch. Never delete and recreate.
- **Production without a cloud is required**, so `Postgres`, `Bucket`, `Stream`, `Volume`, `Route`, `Secret` and `Registry` need self-hosted versions that are fit for production, with failover, backup, restore and upgrade. We run proven open-source engines and write the operations around them, not the engines.
- Every class is marked `dev` or `production`, so a plan always shows when something is running without safety.
- **Going back to an older program keeps the current secrets**, because the old ones may already be revoked.
- **The cost is real.** Three machines need an estimated 15 to 28 GiB of memory each before any program runs, most of it for Ceph. That is why kermanich does not install Ceph yet (section 12). A `Volume` can use a [Ceph cluster that you already run](https://github.com/kermanich/core/blob/main/spec10-ceph.md); without one, own hardware has no replicated volumes, and there is no production `Bucket` on it. The table is in [`base-resources/README.md`](base-resources/README.md).
- Complete cloud types still come first. Shipping only portable types is the mistake Crossplane made.

### Kubernetes compatibility
- **OCI images and registries: fully supported.**
- **Helm charts: imported, not served.** A chart is rendered and translated into kermanich resources before the commit, so what is merged is plain kermanich data. Anything that needs a Kubernetes API at run time (operators, custom resources, webhooks) does not translate and is reported.
- **(v2) Applications translate, Kubernetes add-ons do not.** Of 17 charts tried, 7 need no Kubernetes API, 5 need it in part, and 5 depend on it. Most of those 5 do a job kermanich must do natively: certificates, ingress, metrics.
- **(v2)** Secrets that a chart generates go into OpenBao during import and are kept for later imports. They never reach Git.
- **(v2)** The workload model needs stable names and ordered start, one copy per node, a program's own name and address as variables, and an answer for Kubernetes-style DNS names. Chart hooks become workflow steps.
- **No Kubernetes API at all.**

## 12. Nodes (second, after clouds)

- A standalone agent for Linux 6.12 or newer. It does not depend on keylos.
- All Rust. Existing Rust libraries where a mistake means a container escape: youki to start containers, Firecracker for microVMs.
- Networking is ours, starting on nftables, with our own eBPF datapath later (C in the kernel).
- Cloud disks come from the cloud engines. Other storage gets native plugins by protocol. **Decided on 2026-12-21:** NFS and AWS disks come first. **Changed the same day:** running in production on bare metal is a goal now, so Ceph follows, first as volumes on a cluster that somebody else runs. iSCSI and NVMe over Fabrics follow when somebody needs them.
- Expected saving is modest: an estimated 0.4–0.85 GiB per node at 110 pods. The stronger reasons are security, typed contracts and edge use.

## 13. System design

| Part | Job |
|---|---|
| **Store** | resources, operations, recent audit entries. Embedded Raft behind a narrow interface, so Postgres or FoundationDB can replace it |
| **Core** | API, namespace tree, policy in-process, plans, signatures, deletion gate, operations, workflows, streams, timers |
| **Engines** | plan and act for one cloud each, with no state of their own |
| **Credential broker** | short-lived credentials per step. Engines hold no cloud keys |
| **OpenBao (v4)** | stores secrets, signs workload certificates and tokens. Unmodified, a system service beside the core and outside the cluster: one copy in `dev`, three in production |
| **Courier (v4)** | the only client of OpenBao. Checks placement and `access`, fetches, encrypts for one node. Keeps no values and no data keys |
| **Git sync** | reads configuration, posts plans, writes state. GitHub and GitLab first |
| **Front ends** | CLI, console, and an API for AI agents with their own identity and limits |

### The store (v3)
- **The log is the truth.** Every change to a resource or operation goes to a replicated log first, in groups. Current state on disk is built from it.
- **Memory holds only what can be rebuilt:** indexes, timers, recently used objects. Heartbeats, metrics and raw node status stay in memory and are not logged; only real changes are, such as "node lost".
- Compaction deletes log entries that are already safe in the disk state. Audit entries are exported first. A reader that falls too far behind re-reads the current state.
- The log stores results, not commands or programs, so replay gives the same state on every version.
- Replicas compare checksums. Entries are validated before they are written, and there is a safe way to skip a bad one.
- Rows use a compact binary format. In tests it mattered far more than anything else for the speed of broad queries.

### Secrets and signing (v4)
- **OpenBao down stops nothing that runs.** Nodes keep what they received, encrypted, and restart copies from it. New copies on other nodes wait. Outside access lasts 12 to 30 hours.
- **Containers never call OpenBao** and never hold a token for it. Neither does the core: plain values stay out of its memory, log and backups.
- **It unlocks itself after a power loss** with a key that each machine's TPM releases, or a cloud's key service. The same key is in the recovery kit, split over five people. Without that, lost TPMs would mean lost secrets, backups included.
- **There are two backups now,** the core's first and OpenBao's second. The yearly drill restores both.
- The layout, the tests and what got weaker are in [`secret.md`](base-resources/secret.md) and [`identity.md`](base-resources/identity.md).

### Small programs next to the data (v3)
- Engines can send published, versioned programs that run inside the store: first a built-in "select these, change that if unchanged", later WebAssembly.
- **Programs return proposed changes and never write.** Select on a snapshot, decide, then commit in small groups where nothing has changed meanwhile. Stopping before the commit is the plan.
- No network, clock or randomness, and hard limits on steps and memory. Policy, ownership, audit and the deletion gate apply at commit.

### Scheduling (v3)
- Two levels: a global step gives each cell its share of a service, and the cell's scheduler picks nodes from a compact table in memory. The store rejects a placement whose capacity is gone, so several schedulers can run at once.
- Nodes can offer any countable thing, not only CPU and memory: network rate, address slots, devices.
- Copies of a service are small rows, not full objects.

### Safe external calls (v2)
1. Write the intent with a retry token and a fresh name, then call. A retry reuses the same token.
2. If the result is unknown, retry with the token, or look the resource up by name or owner tag. "Not found" counts only after the longest call time plus the listing delay.
3. If neither is possible, stop and ask.
4. Never reuse a name. Many clouds delete by name, so a late delete would hit the new resource. Where a user needs a fixed name, the new resource is created only after the old one is confirmed gone and the longest call time has passed. The fixed-name case is reasoned, not tested.
5. A periodic listing by owner tag finds what slipped through. It reports strays and never deletes one that may hold data.

### One owner, no leader election
- The store's Raft group elects its own leader. Nothing else needs an election, and there are no idle standby copies.
- **(v2)** Leases are not what keeps creates safe; the procedure above does. They avoid double work, and they protect commands that must not run twice, such as failover.
- The core gives each engine a share of the resources, with a lease and a number that rises on every handover. The store rejects writes with an old number.
- Clouds do not check that number, so an engine rechecks its lease before each call, keeps calls shorter than the lease, and uses idempotency tokens where they exist.

### Packing many engines and plugins
- An idle resource costs a row, not a process. Engines start when there is work and stop when there is none.
- The core sends each job with the data it needs, so an engine's memory follows work in progress.
- Waiting is a timer in the store. One bulk listing serves all types. One quota manager per account hands out API calls.
- Hard limits per engine and plugin. A resource that keeps crashing its engine is parked with the reason.
- Publishing gate: zero writes when nothing changed, recovery from a kill at every step, within budget in a standard benchmark.
- Starting targets: 64 MiB per running engine plus work in progress; 100 MiB for all node agents.
- **(v2)** Measured: 1,957 types take 6.5 MiB, and 100,000 resources on disk cost 3.3 MiB of memory at rest. Durable writes must be grouped: 212 a second one by one, about 5,100 in groups of 50, without replication.

## 14. Scale to design for

| | Per cell | Per organisation |
|---|---|---|
| Objects of all kinds (v3) | 1 million | 10 million |
| Cloud resources | 100,000 | 2 million |
| Nodes | 5,000 | 50,000 |
| Installations fed by one repository | | 200 |

**(v3)** Growth means more cells, not bigger ones. Nothing is transactional across cells, and every revision number includes its cell from the first commit. Each namespace has an object limit. Controllers react to what a change affects, through an index, and never scan; full re-reads are spread over the day.

Drift is found within 5 minutes where events exist, and within 24 hours always. Types load only when used. **(v2)** Cloud read limits, not our memory or CPU, are the expected bottleneck, so step 2 measures them first.

## 15. Order of work

1. **Core on a simulated cloud**, with the file format and Git sync. Gate: no injected fault loses or wrongly deletes a resource, with one repository feeding several installations and several feeding one.
2. **AWS read-only.** Import a real account, write canonical files, show drift, post plans. Gate: syncing those files back plans no changes.
3. **Postgres end to end** on Aurora, RDS and Cloud SQL, through day 1, 2 and 3, with a rollout and a region failover across two installations. Gate: how often the plan matched what happened.
4. **Conversion pilot: 50 AWS resources** checked against the original provider. It decides whether to convert the rest. **(v2)** Extraction with Haiku is cheap, a few dollars per pass over all AWS resources. The unknown cost is hand-written hooks and creating real resources to verify them.
5. **Nodes.** Measure a prototype against kubelet, containerd and Cilium first. **(v3)** `Node` and the network between nodes need their own designs before that, because most base resources depend on them. Then the base resources that need only nodes: `Secret`, `Identity`, `Pod`, `Config`, `Service`, `Job`, `Volume`, `Domain`, `Route`, `NetworkPolicy`, `StatefulService`, `NodeService`.
6. **(v5) The whole way in production on AWS.** Backup and restore of the control plane, protected members, limits and upgrades first. Then the AWS classes of `Postgres` (RDS), `Domain` (Route 53), `Route` (network load balancer), `Volume` (EBS) and `Bucket` (S3), and groups of machines. Gate: a real platform runs there, survives the loss of a machine and of a zone, and rises again from a backup.
7. **(v3) Production without a cloud, as add-ons.** **(v5)** Moved behind AWS. The `external` classes come first. Then self-hosted `Bucket`, because every backup needs it. Then `Registry`, `Postgres`, `Telemetry`, `Cache` and `Stream`, and `Queue` last. Gate: lose any machine, and restore everything from backup onto empty hardware, with no cloud account involved. `Cache` and `Queue` are exempt: they start empty.
8. **Many cells, then the remaining clouds.**

## 16. Licence

Apache-2.0, self-hosted open source. Anything derived from Terraform provider source stays MPL-2.0 in separate files. **(v4)** OpenBao is MPL-2.0 too; we ship it unmodified, as a separate program. The sourcing rules are in [`CLAUDE.md`](CLAUDE.md).

## 17. What is proven and what is still a bet

| # | Assumption | After the prototype |
|---|---|---|
| A1 | Intent first, plus tokens and tag lookups, never orphans or duplicates | holds in simulation; check on a real cloud in step 2 and 3 |
| A2 | Leases make overlapping engines harmless | replaced by the procedure in section 13 |
| A3 | Cloud models are good enough to plan from | about 91% agreement with Terraform on replacement |
| A4 | A pull request plan matches what happens | **open**; the gate of step 3 |
| A5 | One branch with pins feeds many installations | holds, with remembered detached resources |
| A6 | Git carries workflow state for 200 installations | only when split over several repositories or on your own server |
| A7 | Controller and workflow split works for rollouts | holds in simulation |
| A8 | Thousands of types and 100,000 resources fit in a small process | holds |
| A9 | Helm charts translate | applications yes, add-ons no; not yet run |
| A10 | Haiku extracts provider behaviour correctly | holds on six AWS files; Azure and Google untested |

**(v4)** OpenBao was tested on a laptop: three copies, loss of one and two, restart, restore, signing. The courier does not exist yet.

Not tested at all: **all 19 base resource designs (v3)** apart from that, nodes, real TPMs, replicated storage, signatures, policies, moving namespaces, WebAssembly hooks, and real Git hosts.

## 18. Decisions

**Made on 2026-12-19:** production must work without a cloud. No `Pool` and no application queue in the core. Programs and data stay in their own plane. **(v4)** OpenBao stores secrets and signs certificates, instead of a store and signers of our own.

**Still open, with a recommendation each:**
1. **The open decisions from the base resource designs**, among them the protocol for `Queue`. Ceph is decided: yes, volumes on an existing cluster first. They are listed at the end of [`base-resources/README.md`](base-resources/README.md#decisions-for-the-owner).
2. **State exchange above 20 installations:** own Git server, or object storage with conditional writes? Recommended: Git first behind a narrow interface, then decide with measurements.
3. **Who reviews the list of types that hold data?** It decides when a signature is asked for, so it needs a named owner.
4. **A vanished database stops and asks instead of being recreated.** This differs from Kubernetes and Terraform. Recommended: keep it for types that hold data. The designs of `Postgres`, `Volume` and `Bucket` already assume it.
