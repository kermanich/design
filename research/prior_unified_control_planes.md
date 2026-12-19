# Prior attempts at a unified infrastructure control plane (as of 19 Dec 2026)

Conventions: repo dates, releases, stars and issue counts were read from the GitHub API on 2026-12-19. "Vendor" = the party being described supplied the number. "Opinion" = practitioner comment. "Inference" = my reading, not a sourced fact.

## The 10 most decision-relevant findings

1. **A vendor-owned generic contract with provider-specific parts has been tried directly at least twice, and both owners withdrew it.** Crossplane's first model was exactly this (`MySQLInstance` claim bound to a `CloudSQLInstanceClass`) ([design doc](https://github.com/crossplane/crossplane/blob/master/design/design-doc-composition.md)); it was deprecated in v0.12 because it supported only "a fixed number of claim kinds" and one resource per claim ([blog](https://blog.crossplane.io/crossplane-v0-12-upgrades-claims-classes-to-a-more-powerful-composition-approach-plus-more-aws-and-gcp-cloud-service-primitives/)). Pulumi archived its multi-cloud framework: customers "frequently ran into the boundaries of the abstractions", and even "relatively smooth falloff" to cloud-specific layers "wasn't enough" ([issue 844](https://github.com/pulumi/pulumi-cloud/issues/844)).
2. **What survived is the reverse order:** complete 1:1 typed cloud resources first, then abstractions defined by each customer's platform team (Crossplane XRs, kro, Radius Recipes).
3. **The best evidence on machine-converting Terraform providers is Google's, and it is mixed.** Config Connector is leaving its Terraform wrappers for "direct" controllers, largely with agents. Direct kinds rose from 223 (14 Jun 2026) to 633 (18 Dec 2026), but 565 of the 633 are alpha-only. Of 300 legacy Terraform/DCL kinds only 29 now default to the new controller ([CRD report](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/docs/reports/crd_report.csv), [static config](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/pkg/controller/resourceconfig/static_config.go); my counts). New breadth is cheap; behavioural parity is not.
4. **"No plan" is Crossplane's longest-lived complaint.** Issue #1805, "Dry-run option to show the impact of changing the desired state", has been open since 2020-10-05 with 116 reactions ([issue](https://github.com/crossplane/crossplane/issues/1805)).
5. **Cost per installed type broke the Kubernetes-based designs.** provider-aws alone installed 900+ CRDs, and clusters could be unresponsive for up to an hour ([Crossplane](https://blog.crossplane.io/crd-scaling-provider-families/)). Types must load lazily and cost nothing while idle.
6. **Kubernetes compatibility is now the price of entry.** 82% of container users run Kubernetes in production, up from 66% in 2023; Kubernetes, Helm and etcd each sit at 81-87% production use ([CNCF survey](https://www.linuxfoundation.org/hubfs/Research%20Reports/CNCF_Annual_Survey_Report_1.15.26.pdf)). Fly.io rejected Kubernetes and then built a Kubernetes layer; formae added Kubernetes and Helm within seven months of launch; Oxide ships Kubernetes integrations.
7. **Rewriting Kubernetes in Rust is no longer a moat.** Rusternetes, started 9 Mar 2026 and written mainly by one person, reports 462/462 v1.37.2 conformance specs ([repo](https://github.com/calfonso/rusternetes)). Self-reported; I found no CNCF certification submission.
8. **The closest philosophical competitor died.** System Initiative (2019, VC-backed, later "AI native") was archived on 6 Feb 2026 as "no longer being maintained" ([repo](https://github.com/systeminit/si)). Its team now builds Swamp, a small CLI for agents.
9. **Typed commands are a validated gap that incumbents are closing.** Crossplane v2 added Operations, Terraform 1.14 added [Actions](https://developer.hashicorp.com/terraform/language/invoke-actions) (labelled beta in the 1.14 docs; GA status not confirmed), and Swamp's types declare methods. Google's API standards warn that declarative tools cannot interpret custom methods ([AIP-136](https://google.aip.dev/136)).
10. **Best-evidenced wedge: govern what already exists (discover, diff, plan, approve, audit) without requiring migration.** 48% of surveyed teams make out-of-band changes several times a week and only 8% manage IaC at scale without notable issues ([Firefly 2026](https://www.firefly.ai/blog/the-agentic-era-widened-iacs-maturity-gap-our-2026-research-proves-it), vendor survey). HCP Terraform was also suspended 9-15 Dec 2026 ([HCSEC-2026-64](https://discuss.hashicorp.com/t/hcsec-2026-64-security-update-regarding-hashicorp-ci-systems-updated-december-11-2026/78844)). The space is crowded.

## System by system

### Crossplane and Upbound
- **Model:** cloud resources as Kubernetes custom resources (MRs), plus composite resources (XRs) that platform teams define. Providers are mostly generated from Terraform providers through [upjet](https://github.com/crossplane/upjet).
- **Status:** v2.5.0 shipped 2026-11-24; quarterly releases ([README](https://raw.githubusercontent.com/crossplane/crossplane/master/README.md)). CNCF graduated 6 Nov 2025 ([CNCF](https://www.cncf.io/announcements/2025/11/06/cloud-native-computing-foundation-announces-graduation-of-crossplane/)). "Over 70 public adopters" including Nike, SAP and IBM ([project](https://blog.crossplane.io/crossplane-cncf-graduation/)). Upbound has raised about $69M ([Upbound](https://blog.upbound.io/upbound-raises-60m-in-funding-to-advance-its-universal-cloud-platform)).
- **Worked:** customer-defined APIs, continuous reconciliation, neutral governance.
- **Problems:** CRD count, provider memory, no plan, hard debugging, Argo CD friction, weak brownfield import (details under the Crossplane question). In a Q3 2026 CNCF survey (n=195 IaC developers) only 12% gave it five stars for maturity, the lowest of seven tools, while 70% rated its usefulness 4-5 stars ([radar](https://www.cncf.io/wp-content/uploads/2026/11/CNCF-Tech-Radar-survey-W5-261020-3.pdf)).
- **Direction:** Upbound's newest launch is Modelplane, an AI-inference control plane (23 Jun 2026) ([release](https://www.globenewswire.com/news-release/2026/06/23/3316226/0/en/Upbound-Launches-Modelplane-The-Open-Source-Control-Plane-for-AI-Inference.html)).
- **Lesson:** people value the model and distrust the operations.

### ACK (AWS Controllers for Kubernetes)
- **Model:** one controller per AWS service, generated from AWS API models over a shared runtime ([repo](https://github.com/aws-controllers-k8s/community)). 93 active `*-controller` repos.
- **Status:** releases weekly or faster. Since 30 Nov 2025 AWS runs ACK, kro and Argo CD as managed "EKS Capabilities" in AWS-owned infrastructure ([AWS](https://aws.amazon.com/about-aws/whats-new/2025/11/amazon-eks-capabilities)).
- **Problems:** the most-voted issues are almost all missing services (IAM #222, 161 reactions; ACM #482) plus adoption of existing resources (#41).
- **Lesson:** coverage and brownfield adoption are the demand. A cloud will also give this layer away.

### Google Config Connector (KCC)
- **Model:** GCP resources as CRDs; by default a namespace maps to a GCP project ([GEMINI.md](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/GEMINI.md)). Older controllers wrap the Terraform provider or DCL.
- **Status:** v1.163.0 (2026-12-14); 1,372 open issues and PRs, many opened by agents.
- **Why it left Terraform:** Google cites lower CPU and memory, better reconcile latency, structured diffs, native observed state and better lifecycle handling ([docs](https://docs.cloud.google.com/config-connector/docs/concepts/controller-types)); maintainers add that direct code "is much simpler to understand" (GEMINI.md).
- **Agent factory:** "Overseer" runs watcher, coder and reviewer bots ([guide](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/docs/overseer-developer-guide.md)). Four coder bots have about 2,169 merged and 487 closed-unmerged PRs since 18 Jun 2026 (GitHub search; 82% merged).
- **Human cost remains:** one 10-day window had 172 PRs, 261 human feedback items on 117 of them, and recurring errors such as dependency churn and incomplete fixtures. Neither of the two `solve-migration-diff-issues` PRs merged ([retro](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/.agents/journals/retro/2026-11-18.md)). A week later it was 157 items on 76 PRs ([retro](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/master/.agents/journals/retro/2026-11-22.md)).
- **Lesson:** the enabling asset is the oracle: a mock GCP checked against recorded real traffic, fixtures and fuzzers.

### Azure Service Operator (ASO)
- **Model:** CRDs generated from Azure's OpenAPI specs. v1 was abandoned; v2 is "totally independent" and exists because generation gives uniformity, faster coverage and full status ([README](https://github.com/Azure/azure-service-operator)).
- **Status:** v2.23.0 (2026-11-30). It hit the CRD memory problem too and had to add selective installation ([ADR](https://github.com/Azure/azure-service-operator/blob/main/docs/hugo/content/design/ADR-2023-05-Installing-Only-Selected-CRDs.md)).
- **Lesson:** generate from the cloud's own spec. Expect one rewrite if you begin by hand.

### kro
- **Model:** a ResourceGraphDefinition turns a graph of Kubernetes resources into a new typed API; a SIG Cloud Provider subproject ([README](https://github.com/kubernetes-sigs/kro)). Backed jointly by AWS, Google and Azure ([Google](https://cloud.google.com/blog/products/containers-kubernetes/introducing-kube-resource-orchestrator?e=48754805)).
- **Status:** v0.10.0 (2026-11-10), still pre-1.0, yet already managed by AWS.
- **Lesson:** composition is becoming a commodity primitive owned by the clouds.

### Cluster API
- **Model:** clusters and machines as custom resources with per-infrastructure providers. v1.15.0 shipped 2026-12-08.
- **Problems:** Sidero Labs built Omni without it, citing the extra management cluster, no mixing of providers in one cluster, replace-only upgrades that fail on single-node edge, and failures that are "tough to figure out" ([Sidero](https://www.siderolabs.com/blog/why-omni-doesnt-use-cluster-api)). Its Talos providers have moved to community maintenance ([Sidero](https://siderolabs.com/blog/talos-linux-capi-community-maintenance/)).
- **Lesson:** avoid a bootstrap cluster, and support in-place change as well as replacement.

### Radius (Microsoft)
- **Model:** abstract resource types plus swappable "Recipes" (Bicep or Terraform) chosen per environment ([README](https://github.com/radius-project/radius)).
- **Status:** CNCF sandbox since April 2024 ([CNCF](https://cncf.io/projects/radius)); v0.63.0 (2026-12-05); 85 contributors after almost six years. Named adopters date from the [2023 launch](https://azure.microsoft.com/en-us/blog/the-microsoft-azure-incubations-team-launches-radius-a-new-open-application-platform-for-the-cloud/); I found no newer figures.
- **Abstraction evidence:** its `postgreSqlDatabases` type offers `size: S|M|L`, credentials, extensions and server settings. Its documentation must still tell AWS users to mount the RDS root CA by hand ([schema](https://github.com/radius-project/resource-types-contrib/blob/main/Data/postgreSqlDatabases/postgreSqlDatabases.yaml)).
- **Lesson:** clean separation of roles, but the abstraction leaks exactly at security and connectivity.

### KubeVela/OAM and Score
- **KubeVela:** OAM components and traits on Kubernetes; CNCF incubating since Feb 2023 ([CNCF](https://www.cncf.io/projects/kubevela)). In 2025 it had 124 commits and 33 contributors, and admitted its documentation "needs work" ([project](https://kubevela.io/blog/2025/12/20/state-of-kubevela-2025/)). v1.12.0 shipped 2026-12-14.
- **Score:** a small workload spec that declares needed resources and leaves resolution to the platform; CNCF sandbox since July 2024 ([CNCF](https://www.cncf.io/projects/score/)). It is explicitly "not directly involved with infrastructure lifecycle management" ([review](https://github.com/cncf/sandbox/issues/79)).
- **Lesson:** application models persist but stay niche. I found no evidence of either becoming a default.

### Pulumi
- **Model:** general-purpose languages over providers, many bridged from Terraform. v3.281.0 (2026-12-16), 26k stars; Kubernetes operator v2.11.1. Claims 3,700+ customers (vendor, Sept 2025) ([GeekWire](https://www.geekwire.com/2025/seattle-startup-pulumi-bets-big-on-ai-with-neo-an-agent-that-automates-cloud-infrastructure-tasks/)).
- **Direction:** the Neo agent, launched September 2025.
- **Lesson:** adoption came from reusing existing providers and familiar languages. Portability was the part it dropped, after finding more leverage in serving platform teams than application developers ([issue 844](https://github.com/pulumi/pulumi-cloud/issues/844)).

### System Initiative, then Swamp
- **Model:** a live graph model of infrastructure instead of code, later driven by AI agents.
- **Timeline:** repo created July 2019; $15M Series A in June 2023, about $18M total per [TechCrunch](https://techcrunch.com/?p=2559400), while [CB Insights](https://www.cbinsights.com/company/system-initiative/financials) lists $24.25M; archived Feb 2026. Team went from 18 to five ([Changelog](https://changelog.com/friends/130)).
- **Swamp:** created 28 Jan 2026; 1,135 stars. Types declare arguments and methods; every run is recorded; agents build workflows ([repo](https://github.com/swamp-club/swamp)).
- **Lesson:** roughly six and a half years on a new paradigm did not create enough pull. I found no published post-mortem, so the cause is not established.

### Nomad and the HashiCorp stack
- **Nomad:** 2.0.0 on 21 Apr 2026 ([release notes](https://developer.hashicorp.com/nomad/docs/release-notes/v2-0-x)), 2.1.1 in October. HashiCorp positions it for mixed containers, binaries and VMs; its 2026 review gives no user numbers ([HashiCorp](https://hashicorp.com/ar/blog/nomad-in-2026-a-year-of-scale-security-and-ecosystem-velocity)). Alive, niche.
- **CDKTF:** deprecated and archived 10 Dec 2025 ([repo](https://github.com/hashicorp/terraform-cdk)).
- **December 2026 incident:** internal CI was compromised (5 Dec) and HCP Terraform was suspended from 9 to 15 Dec. The final 17 Dec update reports **no evidence** that customer data was accessed through a platform compromise; some customers' own API tokens were misused ([bulletin](https://discuss.hashicorp.com/t/hcsec-2026-64-security-update-regarding-hashicorp-ci-systems-updated-december-11-2026/78844)). Early "breach" headlines overstate that finding. Self-managed products were reported unaffected ([The Hacker News](https://thehackernews.com/2026/12/hashicorp-confirms-hcp-terraform-breach.html)).
- **Lesson:** a hosted control plane holding everyone's credentials is a single outage. Self-hosting and short-lived identity are selling points.

### Docker Swarm, Mesos and DC/OS
- **Mesos:** retired by Apache in August 2025 ([Attic](https://attic.apache.org/projects/mesos.html)). DC/OS support ended October 2021; its vendor had adopted Kubernetes ([Forrester](https://go.forrester.com/blogs/kubernetes-k8s-from-orchestration-war-to-platform-showdown-to-os-standard)) after nearly $250M in funding ([TechTarget](https://www.techtarget.com/it-infrastructure/news/252468124/Mesospheres-Kubernetes-pivot-sets-stage-for-IT-vendor-attrition)).
- **Why (analyst opinion):** Forrester credits CNCF as a launch pad for others to fill gaps, and notes C++ made Mesos harder to contribute to than Go.
- **Swarm:** Mirantis supports it to at least 2030 ([Mirantis](https://www.mirantis.com/blog/mirantis-guarantees-long-term-support-for-swarm/)). Simpler, but it did not win.
- **Lesson:** scale and simplicity both lost to ecosystem and neutral governance.

### CloudFormation, Cloud Control API and CDK
- **Cloud Control** gives uniform CRUD over the CloudFormation registry. I counted about 1,300 AWS types on its [support page](https://docs.aws.amazon.com/cloudcontrolapi/latest/userguide/supported-resources.html). Each AWS service decides what to expose, and legacy types are excluded ([docs](https://docs.aws.amazon.com/cloudcontrolapi/latest/userguide/resource-types.html)).
- **CloudFormation** added drift-aware change sets in Nov 2025: a three-way diff of new template, last template and live state ([AWS](https://aws.amazon.com/about-aws/whats-new/2025/11/configuration-drift-enhanced-cloudformation-sets)).
- **Lesson:** Cloud Control is a better AWS generation source than Terraform Go code, and three-way diff is now table stakes.

### Newcomers, 2025-2026
- **formae** (Platform Engineering Labs, Oct 2025): Pkl schemas, continuous discovery, versioned resource history, plan before apply, and "absorb or revert" for drift; FSL licence ([repo](https://github.com/platform-engineering-labs/formae)). 784 stars, 9 contributors. AWS-only at launch, other clouds in January 2026, then Kubernetes, Helm and `.tfvars` in May to cut migration cost ([InfoQ](https://infoq.com/news/2026/05/formae-k8s-helm-integration)). **The closest live competitor to this idea's Terraform half.** No independent adoption data.
- **Rusternetes** (Mar 2026, Apache-2.0): 216,000+ lines of Rust, pluggable storage, single-binary mode; 843 stars; one author made most commits. **rk8s:** Rust, on Youki, self-described as not for production ([repo](https://github.com/rk8s-dev/rk8s)). **Krustlet** (Rust kubelet): no pushes since Oct 2023.
- **Fly.io:** left Nomad for `flyd`: workers own their state, no global consensus, synchronous market-style placement ([post](https://fly.io/blog/carving-the-scheduler-out-of-our-orchestrator/)). It then built Fly Kubernetes from K3s and Virtual Kubelet for teams that need it ([post](https://fly.io/blog/fks/)); search-indexed docs called it beta and not for critical production use, but on 19 Dec 2026 the [FKS docs URL](https://fly.io/docs/kubernetes/fks-quickstart) redirected to a general docs page, so its current status is **unverified**.
- **Oxide:** racks with a Rust control plane ([Omicron](https://github.com/oxidecomputer/omicron)); $200M in Feb 2026 and $445M in Oct 2026 ([SiliconANGLE](https://www.siliconangle.com/2026/10/09/oxide-computer-raises-445m-to-step-up-data-center-rack-production)). It sells hardware and maintains a [Kubernetes cloud controller](https://github.com/oxidecomputer/oxide-cloud-controller-manager) and an Omni provider.
- **Railway:** runs its own orchestrator and hides it from users ([docs](https://docs.railway.com/platform/compare-to-northflank)).
- **Wing** (cloud language): closed April 2025 after raising $20M ([Calcalist](https://www.calcalistech.com/ctechnews/article/bj90wnmrjl)); developer experience is "not always seen as business-critical" ([farewell](https://docsite-omega.vercel.app/blog/2025/04/09/shutdown)).
- **kcp:** Kubernetes-like API server with isolated workspaces and centrally offered APIs; it dropped workload scheduling in 2023 "due to lack of interest/maintainers" ([README](https://github.com/kcp-dev/kcp)). v0.34.1, December 2026.
- **Inference:** custom orchestrators succeed as hidden internals of a product (Fly, Railway, Oxide), not as something customers adopt directly.

## Which systems tried "generic resource plus provider-specific", and how did it go?

### Takeaway
Vendor-defined portable types were withdrawn or stayed niche. Abstractions authored by the customer over complete concrete types survived.

### Cited Findings
- Crossplane portable claims: deprecated in v0.12 (above). The v2 proposal calls claims an artifact of copying the Kubernetes persistent-volume model ([proposal](https://github.com/crossplane/crossplane/blob/master/design/proposal-crossplane-v2.md)).
- Pulumi Cloud Framework: archived. Reasons given: boundaries hit constantly, Kubernetes became the cross-cloud abstraction, and platform teams were the better customer ([issue 844](https://github.com/pulumi/pulumi-cloud/issues/844)).
- Radius and Score keep the abstract type thin and leave the mapping to the platform team.
- Crossplane composite resources and kro let the customer define the abstract type.

### Inferences
- `PostgresDatabase` plus an `AWSAuroraDatabase` extension repeats the pattern Pulumi reports as insufficient, unless the extension is a **complete, independently usable** resource rather than a bag of overrides.
- Reverse it: `AWSAuroraCluster` is the primary typed resource. `PostgresDatabase` is an optional interface it implements (endpoint, credentials, engine version, backup status, restore command), useful for consumers and policy more than for provisioning.
- Three mandatory levels of abstraction triple the surface where leaks occur. Keep two, and let customers add the third.

### Gaps
- No quantitative data on how often portable types are used in Radius or Score.

## Why did Crossplane users complain, and what did v2 change?

### Takeaway
v2 fixed scoping, composition limits and installed-type bloat. It did not deliver an upstream plan.

### Cited Findings
- **CRD count:** "Ability to disable certain CRDs" had 117 reactions (#2869); one user reported Helm installs hanging because of 901 installed resources ([issue](https://github.com/crossplane/crossplane/issues/2869)). Split into provider families in 2023; v2 adds ManagedResourceDefinitions to activate only what is needed ([docs](https://docs.crossplane.io/v2.2/whats-new/)).
- **Memory and CPU:** 2023 estimates were about 600MB idle, 1.4GB for ten concurrent resources and roughly one core per ten, because each reconcile ran the Terraform CLI 2-3 times ([design doc](https://github.com/crossplane/crossplane/blob/master/design/design-doc-smaller-providers.md)). Calling provider code in-process cut average memory from 1.23GiB to 405MiB on a 1,000-resource test (vendor) ([blog](https://blog.crossplane.io/new-providers-for-crossplane-donated-by-upbound-bring-up-to-4x-cost-savings/)).
- **No plan:** still open; `crossplane render` previews composition output only. Community tools ([crossplane-diff](https://github.com/crossplane-contrib/crossplane-diff)) fill the gap. Deletion detection is the hard part ([thread](https://github.com/crossplane/crossplane/issues/1805)).
- **YAML composition:** native patch-and-transform was removed in v2 in favour of functions written in real languages ([docs](https://docs.crossplane.io/v2.2/whats-new/)).
- **Scoping:** XRs and MRs are namespaced and claims are gone for new types, because cluster-scoped intermediaries had no value to the application owner ([proposal](https://github.com/crossplane/crossplane/blob/master/design/proposal-crossplane-v2.md)).
- **Day 2:** Operations run function pipelines once, on schedule or on change; alpha in the v2.2 docs.
- **Brownfield:** observe-only resources ([#1722](https://github.com/crossplane/crossplane/issues/1722), 95 reactions, closed 2023) and filtered import ([#4141](https://github.com/crossplane/crossplane/issues/4141), still open).
- **Tooling and debugging:** Argo CD friction ([#2773](https://github.com/crossplane/crossplane/issues/2773), closed); tracing one failing composite is "a multi-step archaeology exercise" ([dashboard author](https://itnext.io/unlocking-the-power-of-crossplane-how-crossview-became-the-essential-dashboard-for-modern-b2b873a8fe77), opinion, seen only as a search excerpt).
- **Opinion:** "the providers we required were a major let down" ([HN, Aug 2026](https://news.ycombinator.com/item?id=49422186)); controllers such as Crossplane can "grind" the API server and etcd "to a halt" ([HN, Sep 2026](https://news.ycombinator.com/item?id=49785630)).

### Inferences
- Plan must be a server-side API covering deletes, unknown values and provider-side defaults. Retrofitting it onto a reconciler has taken Crossplane more than six years without an upstream result.

### Gaps
- I found no detailed, named "we left Crossplane" post-mortem from 2025-2026.

## What do ARM/Bicep and Google AIPs get right that Kubernetes and Terraform do not?

### Takeaway
Scope inheritance, attachable cross-cutting resources, standard long-running operations, and a strict boundary around imperative methods.

### Cited Findings
- **Scope tree:** Azure management groups cascade policy and RBAC to descendants; one parent each, at most six levels, 10,000 per directory. Moves can be refused when they break role definitions, and hierarchy is cached for up to 30 minutes ([docs](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview)).
- **Extension resources:** locks and role assignments attach to any resource, or to another extension, through `scope` ([docs](https://learn.microsoft.com/en-us/azure/azure-resource-manager/bicep/scope-extension-resources)). They are cross-cutting; they do **not** carry cloud-specific parameters.
- **Deployment stacks:** a resource that owns a set of resources, with explicit delete-or-detach behaviour and deny settings against out-of-band change. Deny covers the control plane only ([docs](https://learn.microsoft.com/en-us/azure/azure-resource-manager/bicep/deployment-stacks)).
- **What-if:** server-side preview with typed change kinds, but it reports "noise" from defaults, cannot resolve `reference()`, and an empty list is not proof that everything was analysed ([docs](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/deploy-what-if)).
- **Hierarchical names** such as `publishers/123/books/x` ([AIP-122](https://google.aip.dev/122)).
- **Long-running operations:** one standard `Operation` type with typed metadata and response; a newer declarative update may preempt an older one, which is marked `ABORTED` ([AIP-151](https://google.aip.dev/151)).
- **Custom methods:** allowed, but declarative-friendly resources should avoid them except for rare, inherently imperative actions ([AIP-136](https://google.aip.dev/136)). Those resources expose `reconciling`, an `etag` and change validation ([AIP-128](https://google.aip.dev/128)).
- **Kubernetes counter-example:** the Hierarchical Namespace Controller was retired, last push April 2025 ([repo](https://github.com/kubernetes-retired/hierarchical-namespaces)), and it conflicted with Crossplane ([#2414](https://github.com/crossplane/crossplane/issues/2414)).

### Inferences
- The namespace tree is well supported if it is native to names, authorization and storage. HNC was an add-on that propagated objects.
- Attaching type definitions to a subtree has one close relative, kcp. Version skew between subtrees and moves between parents are the risks to design first.
- Commands need a declared relation to desired state: none, updates spec, or temporarily suspends reconciliation.
- Rename either concept: "extension" already means something else to Azure users.

### Gaps
- I found no public document describing Google's internal resource model beyond the AIPs, and no official reason for HNC's retirement.

## What did the Borg and Omega papers say they would do differently?

### Takeaway
Never expose the store, never allow only one grouping, keep configuration as data, and expect dependencies to remain the hard problem.

### Cited Findings
From [Borg, Omega, and Kubernetes (2016)](https://research.google.com/pubs/archive/44843.pdf):
- **"Don't expose raw state":** Omega let trusted clients read and write the store directly. Kubernetes forces all access through an API server for validation, defaulting and versioning.
- **Labels, not numbered tasks:** Borg's index-based jobs were regretted for their rigidity.
- **Port management** by the scheduler was a mistake; one IP per pod fixed it.
- **Reconciliation acts on observation, not a state diagram,** so controllers recover after failure. Choreography is preferred because central orchestration becomes "brittle and rigid".
- **Configuration is unsolved:** domain-specific languages become Turing-complete. Keep data simple and compute in a real language.
- **Dependency management is unsolved:** "almost no system" captures dependency information.

From [the Borg paper (2015)](https://research.google.com/pubs/archive/43438.pdf):
- A job as the only grouping was restrictive; optimising for power users produced about 230 parameters and hurt casual users.
- Good: allocs/pods, introspection shown to every user, and the master as the kernel of an ecosystem.

### Inferences
- For the streaming design: events are hints, and observed state is truth. Controllers must recover from a full re-list, and must not consume the ledger format directly.
- A typed, queryable dependency graph is an explicit unserved need named by Borg's authors.

### Gaps
- The papers do not quantify these costs.

## What made Kubernetes win, and must a replacement be compatible?

### Takeaway
A uniform extensible API, neutral governance and cloud backing. No challenger that stayed incompatible became a general default.

### Cited Findings
- The authors credit uniform metadata/spec/status objects and user-added APIs for enabling generic tools ([paper](https://research.google.com/pubs/archive/44843.pdf)).
- Secondary accounts cite extension without forking, vendor neutrality and managed offerings ([analysis](https://rajatarya.github.io/kubernetes-first-principles/08-why-k8s-won.html), opinion).
- Without compatibility: Mesos retired; DC/OS ended; Swarm is in long-term support; Nomad is niche.
- With compatibility: k3s has 34.7k stars, against 17.2k for Nomad ([k3s](https://github.com/k3s-io/k3s), [Nomad](https://github.com/hashicorp/nomad)).

### Inferences
- **OCI images:** mandatory. **Helm charts:** effectively mandatory for third-party software. **Kubernetes API:** mandatory for replacing clusters, not for managing cloud resources.
- Cheapest credible path: manage existing Kubernetes clusters as one resource type first; offer a conformant API over own nodes later. Rusternetes suggests the API layer is tractable for a small agent-assisted team. Operating it in production is unproven.

### Gaps
- No controlled evidence separates Kubernetes' technical merits from Google and CNCF sponsorship.

## What are realistic team sizes and timelines?

### Takeaway
Historically, dozens of people and five to ten years. Agents compress breadth, not trust.

### Cited Findings
- **Borg:** "dozens of engineers" over more than a decade ([paper](https://research.google.com/pubs/archive/43438.pdf)).
- **Crossplane:** launched Dec 2018 ([proposal](https://github.com/crossplane/crossplane/blob/master/design/proposal-crossplane-v2.md)), v2 in Aug 2025 ([InfoQ](https://www.infoq.com/news/2025/08/crossplane-applications-v2)); 3,000+ contributors, with a sponsor of about 87 staff ([Tracxn estimate](https://tracxn.com/d/companies/upbound/__mOwNsdVeVYhdRB6HaPjVbPREvDC1W7TfMQncr4wGjd0)).
- **System Initiative:** 2019-2026, 18 people at one point, no sustained product.
- **formae:** 9 contributors reached four more clouds three months after launch and Kubernetes after seven.
- **KCC agents:** about 410 additional direct kinds in six months, with Google reviewers and an existing test harness.
- **Rusternetes:** conformance claim in about nine months.

### Inferences
- A small team with agents can plausibly deliver a control plane plus one cloud's main types in a year. It cannot plausibly deliver Kubernetes replacement, Terraform replacement, a custom runtime and all clouds together; no precedent did even two.

### Gaps
- KCC's retros list "cost per merged PR" of 6 to 104 million with no unit stated (probably tokens). Get the unit before budgeting from it.

## Synthesis

### Recurring causes of failure
1. **Portable abstraction owned by the vendor** (Crossplane v0, Pulumi Cloud Framework).
2. **All-or-nothing adoption** (System Initiative, Wing, DC/OS). Survivors sit beside Terraform and Kubernetes.
3. **Thin or untrusted provider coverage** (ACK's top issues; Crossplane opinion).
4. **Inherited runtime weight** from Terraform CLIs or CRDs (Crossplane, KCC, ASO).
5. **No preview, weak import, opaque debugging** (Crossplane, Cluster API).
6. **No business pull:** developer delight without a budget holder (Wing).
7. **Single-vendor control** against a neutral ecosystem (Mesos, Swarm).

### Unserved needs
- Trustworthy plan for a continuously reconciling system.
- Brownfield discovery and adoption across clouds.
- Typed, audited day-2 operations.
- Safe agent access: 62% of teams let agents change production only with approval, 19% autonomously ([Pulumi survey](https://www.pulumi.com/state-of-agentic-infrastructure/), n=510, vendor). Teams most want approval gates (52%) and agent observability (48%) ([Firefly](https://www.firefly.ai/blog/the-agentic-era-widened-iacs-maturity-gap-our-2026-research-proves-it), vendor).

### Recommended wedge (inference)
**A self-hosted system of record and change gate for existing cloud estates:** import Terraform state, discover unmanaged resources, show drift, produce a reliable plan, and run approved typed commands with a ledger. One cloud, 50-100 resource types at production quality, agent access from day one, read-only before write.

- **For:** drift and ClickOps data; Crossplane's most-voted issues; ACK adoption requests; the December HCP Terraform suspension, which pushed users to ask for alternatives ([HN thread](https://news.ycombinator.com/item?id=50889233), opinion).
- **Against:** formae, Firefly, Pulumi and the clouds are already there; AWS gives part of it away; System Initiative failed nearby. The survey data is vendor-supplied and shows pain, not willingness to switch.
- **What would change this view:** design partners who say nodes and runtime cost, not change safety, is what they would pay to fix.

### Where the evidence contradicts the greenfield idea
| Idea | Evidence |
|---|---|
| Generic contract plus cloud extension | Withdrawn by Crossplane and Pulumi; invert it |
| Replace Kubernetes and Terraform at once | No precedent; survivors coexist |
| Convert Terraform providers to Rust with a small model | Google and Azure moved to or chose API-spec generation; use Terraform schemas as hints and recorded API traffic as the oracle |
| Custom node runtime as a pillar | No evidence of demand found; defer |
| Namespace tree | **Supported** by Azure, if native |
| Typed commands with a ledger | **Supported**, with incumbents closing in |
| Event-driven streaming | Compatible only if level-based recovery is kept |
