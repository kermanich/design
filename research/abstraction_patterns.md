# Abstraction patterns: generic contracts with provider specializations (worked example: managed PostgreSQL)

Facts checked 2026-12-19. Versions read: Terraform providers aws v6.75.0, google v8.12.0, azurerm v5.16.0; CloudNativePG (CNPG) 1.31.0; Gateway API v1.7.1; Cluster API v1.15.1; Crossplane v2.5.0; Kubernetes v1.38.0 (GitHub latest releases that day). Provider replace/in-place facts come from provider docs and source on `main`. Nothing was executed against a cloud. "Inference" marks my own reasoning.

## The 10 most decision-relevant findings

1. **The closest precedent was tried and withdrawn.** Crossplane first shipped portable claims (`MySQLInstance`, `KubernetesCluster`) bound to provider classes. Its maintainers wrote that this core set "has begun to limit Crossplane" because claims suffer the lowest-common-denominator problem ([design doc](https://github.com/crossplane/crossplane/blob/main/design/design-doc-composition.md)). They moved to user-defined composition. Pulumi archived `@pulumi/cloud` because users "frequently ran into the boundaries of the abstractions", even with good fall-through to raw resources ([issue 844](https://github.com/pulumi/pulumi-cloud/issues/844)).
2. **What held: a narrow contract over a shared protocol, typed tiers, executable conformance, and an operator-chosen class.** Gateway API is the best model ([conformance](https://github.com/kubernetes-sigs/gateway-api/blob/main/site/content/en/docs/conformance/_index.md)).
3. **What failed: untyped escape hatches.** Ingress annotations ended with the retirement of ingress-nginx: "Yesterday's flexibility has become today's insurmountable technical debt" ([Kubernetes blog](https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/)).
4. **A separately attached extension object is the wrong place for provider parameters of a database.** Many of them are fixed at creation (KMS key, subnet, storage type, private-access mode), so an extension that arrives late means a blocked create or a replacement. Gateway API says attachment has "meaningful challenges" and often config belongs inside the API ([GEP-713](https://gateway-api.sigs.k8s.io/geps/gep-713/)).
5. **Storage size is not a portable Postgres field.** Four of the nine services compared (Aurora including Limitless, AlloyDB, Neon, DSQL; the others are RDS, Cloud SQL, Azure, CNPG, Crunchy) have no provisioned size, and shrink behaviour differs on the rest.
6. **"Restore to point in time" creates a new database nearly everywhere.** Neon overwrites the branch in place. One command name with both meanings would be dangerous.
7. **"Promote replica" is two operations**: detach into an independent server, or switch roles with the primary. RDS does the first; Azure exposes both.
8. **The same field can have a different mutation cost per provider**, so the contract needs transition metadata (in place, restart, replace), not only types. This also drifts: Cloud SQL shrink went from replace to in-place in google provider 8.5.0 (2026-09-29, [changelog](https://github.com/hashicorp/terraform-provider-google/blob/main/CHANGELOG.md)), while that provider's [docs page](https://github.com/hashicorp/terraform-provider-google/blob/main/website/docs/r/sql_database_instance.html.markdown) still says size "cannot be reduced".
9. **Wire-compatible is not the same as Postgres.** Aurora DSQL has optimistic concurrency, a 3,000-row transaction limit, no temporary tables and IAM login. It should satisfy an endpoint trait, not be a `PostgresDatabase` implementation.
10. **Demand for moving workloads is weak; demand for consistency is better supported.** The UK CMA found "less than 1% of customers switch provider each year" ([final decision summary, 2025-07-31](https://assets.publishing.service.gov.uk/media/688b20e6ff8c05468cb7b120/summary_of_final_decision.pdf)).

## Q1. Which abstractions held, which leaked, and why?

### Takeaway
Abstractions held when they covered a real shared protocol, kept the portable part small, typed the optional part, tested it, and let an operator choose the implementation. They leaked when the vendor-specific part was an untyped string map or when a core team tried to own portable kinds for whole product categories.

### Cited Findings

| Precedent | Mechanism | Worked | Hurt |
|---|---|---|---|
| **Gateway API** | `GatewayClass` names the controller. Features are Core (portable, all implementations), Extended (same semantics, not universal, still in the schema) or Implementation-specific (only through typed extension points) ([source](https://github.com/kubernetes-sigs/gateway-api/blob/main/site/content/en/docs/conformance/_index.md)). Classes publish `status.supportedFeatures`, standard since 1.4 and the basis for conformance reports ([GEP-2162](https://github.com/kubernetes-sigs/gateway-api/blob/main/geps/gep-2162/index.md)). | Claims are tied to test results. Reports must pass all Core tests and cover release n or n-1 ([levels](https://github.com/kubernetes-sigs/gateway-api/blob/main/site/content/en/docs/conformance/levels.md)). | Extended support is uneven (see below). |
| **Policy attachment** | A separate object targets another object and augments it ([GEP-713](https://gateway-api.sigs.k8s.io/geps/gep-713/)). | Typed, different owner than the target. | Discoverability ("how an object owner gets to know" what affects it), status fan-out, precedence rules based on creation time. |
| **Ingress** | Tiny core plus controller annotations. | Adoption. | The 1.0 migration tool translates just over 30 common annotations and has to warn on the untranslatable ones such as `configuration-snippet` ([blog](https://kubernetes.io/blog/2026/03/20/ingress2gateway-1-0-release/)). Snippets came to be seen as "serious security flaws" ([retirement post](https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/)). |
| **StorageClass / CSI** | Admin-owned class; user names it. Parameters are opaque to the orchestrator; optional RPCs are found through capability calls ([CSI spec](https://github.com/container-storage-interface/spec/blob/master/spec.md)). | Clean "who picks" split. | StorageClass is immutable, so performance could not be changed later. A second object, `VolumeAttributesClass`, was needed ([KEP-3751](https://github.com/kubernetes/enhancements/blob/master/keps/sig-storage/3751-volume-attributes-class/README.md)), GA in 1.34 ([docs](https://kubernetes.io/docs/concepts/storage/volume-attributes-classes/)). |
| **Cluster API** | `infrastructureRef` to any kind that meets a documented contract. A CRD label maps contract version to CRD version ([InfraCluster contract](https://cluster-api.sigs.k8s.io/developer/providers/contracts/infra-cluster)). Core must not import provider types ([overview](https://cluster-api.sigs.k8s.io/developer/providers/contracts/overview)). | Provider and core evolve separately. Few mandatory rules. | The contract encoded a self-managed topology. For EKS/GKE, one real thing had to be split into two kinds, one a "pass-through layer only" ([CAEP](https://github.com/kubernetes-sigs/cluster-api/blob/main/docs/proposals/20220725-managed-kubernetes.md)). |
| **DRA** | Device classes plus CEL selection over published device attributes; stable in 1.35 ([docs](https://kubernetes.io/docs/concepts/scheduling-eviction/dynamic-resource-allocation/)). | Request by capability, not by product. | Not assessed. |
| **Open Service Broker** | Catalog, plans, provision, bind. | Binding as a first-class step with rotation fields ([v2.17 notes](https://github.com/cloudfoundry/servicebroker/blob/master/release-notes.md)). | The Kubernetes client, Service Catalog, is [archived](https://github.com/kubernetes-retired/service-catalog), last push February 2022. |
| **Crossplane** | v0.x: claim + class. Now: organization-defined XRDs composed from high-fidelity managed resources. v2 (2025-08-14) dropped claims and native composite connection details ([what's new](https://docs.crossplane.io/latest/whats-new/)). | High-fidelity base layer ([API design](https://github.com/crossplane/crossplane/blob/main/design/one-pager-managed-resource-api-design.md)). | Untyped class parameters were parsed from strings and could be lost "without notifying the Crossplane user"; they moved to one typed class kind per managed resource ([doc](https://github.com/crossplane/crossplane/blob/main/design/defunct/one-pager-strongly-typed-class.md)). |
| **Azure extension resources** | Cross-cutting kinds (locks, role assignments, policy assignments) attach to any resource by `scope` ([list](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/extension-resource-types)). | Fits concerns with their own owner and lifecycle. | It is not used to specialize a resource's own parameters. |
| **Dapr** | Component interface with a feature matrix and Alpha/Beta/Stable certification backed by conformance tests ([lifecycle](https://docs.dapr.io/operations/components/certification-lifecycle/)). | Honest feature matrix. | CRUD is the only state-store feature every listed store has ([table](https://docs.dapr.io/reference/components-reference/supported-state-stores/)); the docs tell apps to query capabilities and adapt ([overview](https://docs.dapr.io/developing-applications/building-blocks/state-management/state-management-overview/)). |
| **JDBC / Go CDK** | Portable API plus a *typed* escape: `unwrap(Class<T>)` ([JDBC](https://docs.oracle.com/en/java/javase/21/docs/api/java.sql/java/sql/Wrapper.html)), `As(&providerType)` ([Go CDK](https://gocloud.dev/concepts/as/)). | Leaving portability is explicit in code. | Code that uses it must be ported, as Go CDK states. |
| **OpenTelemetry** | Shared attributes, then system-specific conventions that extend them, with per-attribute stability ([database](https://opentelemetry.io/docs/specs/semconv/db/database-spans/), [PostgreSQL](https://opentelemetry.io/docs/specs/semconv/db/postgresql/)). | Fields graduate one at a time. | Not assessed. |
| **Terraform** | Same workflow, different resources per provider ([HashiCorp](https://developer.hashicorp.com/terraform/intro/use-cases)). | Full fidelity. | No portable contract at all. |

- My count of the v1.6 Gateway API [reports](https://github.com/kubernetes-sigs/gateway-api/tree/main/conformance/reports/v1.6), one report per implementation, 16 that report HTTPRoute features: **none of the 26 Extended HTTPRoute features is supported by all 16**. The most common reach 15. Envoy Gateway, Istio, kgateway support all 26; GKE Gateway 7; AWS Load Balancer Controller 4. Caveat: some products file several reports and I used one.

### Inferences
- The two cloud-vendor load balancer implementations are near the bottom of that table. Clouds implement the protocol core and little else. Expect the same for databases: make Extended features individually negotiable.
- Crossplane's failure was partly topology: one claim bound to exactly one managed resource, while real services need several (Aurora needs a cluster, at least one instance, a subnet group, a parameter group). A generic resource must *compose*, not alias.

### Gaps
- I found no maintainer retrospective that measures how many Crossplane users write portable multi-cloud XRDs.

## Q2. Inheritance, traits, composition or attached extension?

### Takeaway
Use concrete, full-fidelity provider types as the base; traits for consumption and commands; composition through a class for the portable intent kind; attachment only for concerns with their own lifecycle. Do not use type inheritance, and do not attach provider parameters as a separate object.

### Cited Findings
- Precedent for traits: Knative's `Addressable` reads `status.address.url` from any kind, marked by a CRD label ([source](https://github.com/knative/pkg/blob/main/apis/duck/README.md)). The Service Binding spec defines a "Provisioned Service" as any resource with `.status.binding` ([spec](https://servicebinding.io/spec/core/1.1.0/)). Cluster API does the same with a versioned label.
- Fixed-at-creation provider parameters (change forces replacement):
  - RDS instance: engine, KMS key, encryption flag, AZ, username, database name ([instance.go](https://github.com/hashicorp/terraform-provider-aws/blob/main/internal/service/rds/instance.go)). Aurora adds subnet group, engine mode, scalability type ([cluster.go](https://github.com/hashicorp/terraform-provider-aws/blob/main/internal/service/rds/cluster.go)).
  - Cloud SQL: region, encryption key, collation ([source](https://github.com/hashicorp/terraform-provider-google/blob/main/google/services/sql/resource_sql_database_instance.go)).
  - Azure: customer key block, delegated subnet, geo-redundant backup, storage type, storage decrease, version downgrade ([docs](https://github.com/hashicorp/terraform-provider-azurerm/blob/main/website/docs/r/postgresql_flexible_server.html.markdown)).
  - AlloyDB: location, KMS key ([Cluster.yaml](https://github.com/GoogleCloudPlatform/magic-modules/blob/main/mmv1/products/alloydb/Cluster.yaml)); private access method cannot be changed ([docs](https://docs.cloud.google.com/alloydb/docs/private-ip)).

### Inferences

| Criterion | Inheritance | Trait on concrete kind | Composition via class | Attached extension object |
|---|---|---|---|---|
| Static typing | Good, but forces one parent | Best: compiler checks the mapping | Good if class parameters use the concrete schema | Weak: pairing checked at runtime |
| Evolution | Parent change breaks all children | Trait and kind version separately | Class version pinned per use | Two versions plus merge rules |
| Import of native resources | Must invent a parent | **Best: import concrete, trait comes free** | Needs an adopt step | Needs both objects invented |
| Create-time atomicity | Yes | Yes | Yes | **No** |
| Single writer per field | Yes | Yes | Yes, if enforced | No: precedence rules needed |

**Recommended model: two shipped layers plus traits, with class as data.**
1. **Concrete kinds** (`aws.AuroraPostgresCluster`): generated from provider schema, complete, usable alone.
2. **Traits** (`SqlEndpoint`, `Backupable`, `PitrRestorable`, `FailoverCapable`, `ComputeScalable`): implemented by concrete kinds through a checked mapping.
3. **Portable intent kind** (`PostgresDatabase`): optional, composes concrete children through a class. It implements the same traits, so consumers cannot tell the difference.

"Engine/cloud class", the proposal's middle level, becomes a **class object (data)**, not a type level. Add a third *type* level only if at least three implementations share non-trivial semantics that the top kind cannot state. `SqlDatabase` above `PostgresDatabase` fails that test: the consumer protocol differs.

**Where provider parameters go**
- Platform-owned defaults: in the class, using the concrete type's schema. Split into `create` (immutable) and `tune` (mutable) from day one; this is the VolumeAttributesClass lesson.
- User-owned parameters: an embedded tagged union inside the same object, in the same transaction (`provider: AwsAurora { … }`). Using it marks the object non-portable, as Go CDK's `As` does.
- Separate attached objects: only for independent lifecycle and owner, as on Azure: locks, role grants, alert rules, backup policy.

**Capability negotiation.** The controller publishes features per class, region and engine version, and conformance tests derive from that claim. Admission rejects a request that needs an unsupported feature. Never ignore, never emulate silently.

### Gaps
- The trait recommendation rests on Kubernetes duck typing, which is checked by convention. I found no infrastructure control plane with compiler-checked trait mappings at scale.

## Q3. Worked example: managed PostgreSQL

### Takeaway
About ten fields are truly portable. Sizing, HA, backup retention, networking, keys and maintenance share names but not meaning. The contract should state outcomes ("survives zone loss") and let the class choose mechanisms.

### Cited Findings: comparison

**Version, compute, storage**

| | Major upgrade | Compute | Storage and shrink |
|---|---|---|---|
| **RDS PostgreSQL** | In place; read replicas upgraded too; most extensions are not ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_UpgradeDBInstance.PostgreSQL.MajorVersion.html)). Blue/green available | Instance class | Provisioned; "can't deallocate" in place ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_PIOPS.ModifyingExisting.html)); shrink only via blue/green, to at least 1.2× used ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/blue-green-deployments-creating.html)) |
| **Aurora PostgreSQL** | Changing version is an outage ([provider](https://github.com/hashicorp/terraform-provider-aws/blob/main/website/docs/r/rds_cluster.html.markdown)) | Instance class, or 0–384 ACU range on newest versions, about 2 GiB per ACU ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/aurora-serverless-v2.how-it-works.html)) | No size field; grows and frees space itself ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/Aurora.Overview.StorageReliability.html)) |
| **Aurora Limitless** | Special `16.X-limitless` versions | Shard group, 16–6144 ACU; no writer/reader instances; no SERIALIZABLE ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/limitless-reqs-limits.html)) | Aurora I/O-Optimized only |
| **Aurora DSQL** | No version field ([provider](https://github.com/hashicorp/terraform-provider-aws/blob/main/website/docs/r/dsql_cluster.html.markdown)) | None | None; scales itself ([docs](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-unsupported-features.html)) |
| **Cloud SQL** | In place with `pg_upgrade`; replicas included ([docs](https://docs.cloud.google.com/sql/docs/postgres/upgrade-major-db-version-inplace)) | `tier` + `edition` | Provisioned, autoresize. Shrink in place with possibly "considerable downtime" ([docs](https://docs.cloud.google.com/sql/docs/postgres/about-storage-shrink)) |
| **AlloyDB** | In place, roughly 20 min or more downtime; not for PG 19 during its Preview ([docs](https://docs.cloud.google.com/alloydb/docs/cluster-upgrade)) | CPU count/machine type; read pool nodes | No size field; grows itself ([docs](https://docs.cloud.google.com/alloydb/docs/overview)) |
| **Azure Flexible Server** | In place, irreversible; replicas must be deleted first; HA disabled then re-enabled; some extensions block ([docs](https://learn.microsoft.com/en-us/azure/postgresql/configure-maintain/concepts-major-version-upgrade)) | SKU name | Provisioned; grow only ([docs](https://learn.microsoft.com/en-us/azure/postgresql/scale/concepts-scaling-resources)); decrease forces replacement in Terraform |
| **CNPG** | Image change runs offline `pg_upgrade`; whole cluster down; replicas re-cloned; old backups unusable for PITR across versions ([docs](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/postgres_upgrades.md)) | Pod resources × `instances` | PVC size; webhook rejects decrease ([docs](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/storage.md)) |
| **Neon** | None in place: create a new project and migrate ([docs](https://neon.com/docs/postgresql/postgres-upgrade)) | Min/max CU ([docs](https://neon.com/docs/manage/projects)) | No size field found |
| **Crunchy Bridge** | Scheduled, runs in maintenance window ([docs](https://docs.crunchybridge.com/how-to/upgrade)) | `plan_id` | `storage` in GB ([API](https://docs.crunchybridge.com/api/cluster)); shrink not checked |

**HA, backup, restore**

| | HA meaning | Retention and PITR | Restore target |
|---|---|---|---|
| **RDS** | Multi-AZ instance: synchronous standby, not readable ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/Concepts.MultiAZSingleStandby.html)); failover typically 60–120 s ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/Concepts.MultiAZ.Failover.html)). Multi-AZ *cluster*: semisynchronous, two readable ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/multi-az-db-clusters-concepts.html)) | 0–35 days ([provider](https://github.com/hashicorp/terraform-provider-aws/blob/main/website/docs/r/db_instance.html.markdown)) | New instance; default parameter group unless specified ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_PIT.html)) |
| **Aurora** | Storage always spans 3 AZs; compute HA means having a reader; usually under 60 s ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/Concepts.AuroraHighAvailability.html)) | 1–35 days, cannot be disabled ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/Aurora.Managing.Backups.html)) | New cluster; API callers must also create the instance ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/aurora-pitr.html)) |
| **DSQL** | Built in | Opt-in, up to 35 days ([docs](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/backup-aurora-dsql.html)) | New cluster |
| **Cloud SQL** | `REGIONAL`: synchronous disk replication; about 60 s unavailable ([docs](https://docs.cloud.google.com/sql/docs/postgres/high-availability)) | Log retention up to 7 (Enterprise) or 35 days (Plus) ([docs](https://docs.cloud.google.com/sql/docs/postgres/editions-intro)) | PITR: new instance only ([docs](https://docs.cloud.google.com/sql/docs/postgres/backup-recovery/pitr)). Backup restore may **overwrite** an instance ([docs](https://docs.cloud.google.com/sql/docs/postgres/backup-recovery/restore)) |
| **AlloyDB** | `REGIONAL` is the default ([provider](https://github.com/hashicorp/terraform-provider-google/blob/main/website/docs/r/alloydb_instance.html.markdown)) | 1–35 days, default 14 ([docs](https://docs.cloud.google.com/alloydb/docs/backup/overview)) | New cluster |
| **Azure** | `ZoneRedundant` or `SameZone`; the latter does not survive zone loss; standby not readable; not on Burstable for zone-redundant ([docs](https://learn.microsoft.com/en-us/azure/postgresql/high-availability/concepts-high-availability)) | 7–35 days ([docs](https://learn.microsoft.com/en-us/azure/postgresql/backup-restore/concepts-backup-restore)) | New server |
| **CNPG** | `instances` ≥ 2; synchronous mode is configurable | Delegated to backup plugin; `retentionPolicy` deprecated ([API](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/cloudnative-pg.v1.md)) | New cluster ([docs](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/recovery.md)) |
| **Neon** | No standby compute; storage is multi-AZ; AZ failure recovery 1–10 min ([docs](https://neon.com/docs/introduction/high-availability)) | Plan-dependent history window | **Same branch, overwritten**; connection details unchanged; backup branch kept ([docs](https://neon.com/docs/introduction/branch-restore)) |
| **Crunchy** | `is_ha` boolean | 10 days; longer retained backups have no PITR ([docs](https://docs.crunchybridge.com/concepts/backups)) | New fork, new connection string |

**Network, keys, auth, operations**

- **Private access.** RDS/Aurora use subnet groups. Azure uses a *delegated* subnet or a private endpoint, and a server cannot move network later ([docs](https://learn.microsoft.com/en-us/azure/postgresql/network/concepts-networking-private)). Cloud SQL private IP cannot be deactivated once on ([docs](https://docs.cloud.google.com/sql/docs/postgres/instance-settings)).
- **Customer keys.** RDS and Aurora cannot change key in place ([RDS](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/Overview.Encryption.html), [Aurora](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/Overview.Encryption.html)). Azure fixes the key *mode* at creation but supports key version rotation ([docs](https://learn.microsoft.com/en-us/azure/postgresql/security/security-data-encryption)). Cloud SQL supports re-encryption after rotation ([docs](https://docs.cloud.google.com/sql/docs/postgres/cmek)).
- **Auth.** RDS: 15-minute SigV4 token ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/UsingWithRDS.IAMDBAuth.html)). Cloud SQL: OAuth 2.0 access token ([docs](https://docs.cloud.google.com/sql/docs/postgres/iam-authentication)). Azure: Entra JWT ([docs](https://learn.microsoft.com/en-us/azure/postgresql/security/security-entra-concepts)). DSQL: IAM roles mapped to database roles ([docs](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/authentication-authorization.html)). CNPG: generated `basic-auth` secrets with URI ([docs](https://github.com/cloudnative-pg/cloudnative-pg/blob/main/docs/src/applications.md)).
- **Parameters.** RDS static parameters need a reboot, and a parameter group is shared by every instance attached to it ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/parameter-groups-overview.html)). Neon does not allow instance-level parameters, with one exception ([docs](https://neon.com/docs/reference/compatibility)).
- **Extensions.** Each service allows its own list. Neon roles cannot install others (same page); Azure blocks some upgrades by extension.
- **Maintenance window.** RDS: weekly range. Cloud SQL: one hour by day/hour plus an update track. Azure: day, hour, minute UTC. Crunchy: start hour only, typically three hours. DSQL says windows are not needed.
- **Deletion.** RDS: protection flag, final snapshot, optional retained automated backups ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_DeleteInstance.html)). Cloud SQL: protection plus final backup ([docs](https://docs.cloud.google.com/sql/docs/postgres/delete-instance)). Azure: deleted server restorable for five days, not guaranteed ([docs](https://learn.microsoft.com/en-us/azure/postgresql/backup-restore/how-to-restore-dropped-server)). Crunchy: `is_protected`; backups kept 5 days if the cluster ran at least 5. AlloyDB's `deletion_protection` is a Terraform-side guard only ([provider](https://github.com/hashicorp/terraform-provider-google/blob/main/website/docs/r/alloydb_cluster.html.markdown)).

### Inferences: field classification

**(a) Portable, same meaning (Core)**: major version (allowed set per class); region through the class; initial database and owner names (create-only); endpoint host, port, CA; tags; deletion protection and final backup *enforced by our control plane*, pushed down where native; `source` at creation (empty, from backup, from point in time).

**(b) Portable in name only**

| Field | Why it differs | Contract form |
|---|---|---|
| HA | Standby, reader count, shared storage, or none | `survives: Node \| Zone \| Region`; `readableStandby` as Extended |
| Compute | SKU, ACU, CU, plan, pod resources | Minimum vCPU/memory, resolved SKU in status; `autoscale{min,max}` Extended |
| Storage size | Absent on 4 of 9 | Extended `ProvisionedStorage`; generic `maxBytes` guard |
| Backup retention | Minimum 0, 1 or 7 days; PITR may be shorter than retention | `pitrWindow ≥ N days` as a lower bound |
| Private access | Subnet, delegated subnet, peering, endpoint | `networkAttachment` reference; class chooses mechanism |
| Encryption key | Same idea, different mutability | Key reference plus transition metadata |
| Parameters | Different allow lists and restart rules | Typed `postgresParameters`, checked against the class's published list |
| Maintenance window | Granularity | Extended; weekly UTC start + duration, rounding reported |

**(c) Provider-only** (concrete type or tagged union): ACU platform version, I/O-Optimized, promotion tiers, Global Database, Cloud SQL edition, data cache, update track, AlloyDB columnar engine, Azure storage tier, Azure elastic cluster size, CNPG fencing and tablespaces, Neon branches.

**Type sketch** (illustrative Rust)

```rust
// Portable intent
struct PostgresDatabaseSpec {
  class: ClassRef<PostgresClass>,        // platform team picks the implementation
  version: PgMajor,                      // in place | restart | replace: per class
  compute: MinCompute { vcpu, memory },  // floor; resolved SKU in status
  availability: Survives,                // Node | Zone | Region
  pitr_window: AtLeast<Days>,
  network: Ref<dyn NetworkAttachment>,
  encryption: Option<Ref<dyn CryptoKey>>,
  source: Source,                        // Empty | Backup(ref) | PointInTime{db, at}
  deletion: Deletion { protect, final_backup },
  extended: Vec<PgExtended>,             // ProvisionedStorage, Autoscale, ReadableStandby…
  provider: Option<PgProvider>,          // closed union; same transaction; marks non-portable
}
enum PgProvider { AwsRds(RdsTuning), AwsAurora(AuroraTuning), GcpCloudSql(..), AzureFlex(..), Cnpg(..) }

struct PostgresClass<P: PgImplementation> {
  create: P::CreateParams,               // concrete schema, immutable
  tune: P::TuneParams,                   // mutable later
  user_may_set: FieldMask<P>,
}
trait PgImplementation {
  type Children;                         // Aurora: cluster + N instances + groups
  fn compose(spec, class) -> Result<Self::Children, Unsupported>; // never silently drop
  fn project(children) -> PostgresDatabaseView;                   // used for import
  fn transition(old, new) -> Transition; // InPlace | Restart{est} | Replace | Forbidden
  const FEATURES: FeatureSet;            // published and conformance-tested
}
// Concrete kinds implement traits directly, with or without a generic parent
impl SqlEndpoint<Postgres> for AwsAuroraPostgresCluster { … }
impl SqlEndpoint<PostgresWire> for AwsDsqlCluster { … }      // not Postgres
```

**Rules for drawing the line**
1. Abstract over a consumer *protocol*, never a product category.
2. Core needs at least three independent implementations with the same unit, default, failure meaning and an observable test.
3. Same meaning but not universal: Extended with a typed feature. Anything else: provider-only.
4. Mutability is part of the meaning. Publish it per class and show it in the plan.
5. State floors and outcomes; report the resolved exact value in status.
6. If the control plane can enforce a behaviour uniformly (deletion guard, final backup), make it Core and do not depend on the provider.
7. No string maps. Unknown provider fields live only in the generated concrete type.
8. `project(compose(x))` must preserve x; otherwise import and drift detection break.
9. Fields move Extended to Core, never back.
10. One writer per field. Once the generic parent owns a child field, direct edits to it are rejected or explicitly released.

### Gaps
- Crunchy shrink, Neon maintenance settings and RDS/Cloud SQL support for Postgres 19 were not verified.
- Failover times are vendor statements, not measurements.

## Q4. Which day-2 commands are portable?

### Takeaway
Backup, restart, scale and credential rotation are portable as intent, with per-class cost. Restore, promote and major upgrade need to be split or parameterized before they are safe to share.

### Cited Findings and classification

| Command | Evidence | Ruling |
|---|---|---|
| `BackupNow` | Broadly available, but Azure excludes Burstable and caps at seven on-demand backups ([docs](https://learn.microsoft.com/en-us/azure/postgresql/backup-restore/concepts-backup-restore)) | Extended, near universal |
| `RestoreToNew{at}` | New resource on all but Neon | Core. Returns a reference to a **new** resource; parameters may not carry over (RDS) |
| `RewindInPlace{at}` | Neon; Cloud SQL from a backup | Separate, destructive, Extended |
| `Failover{planned\|forced}` | Azure has both modes; RDS is reboot with failover ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/Concepts.MultiAZ.Failover.html)); Aurora takes a target reader ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/aurora-failover.html)); AlloyDB to standby ([docs](https://docs.cloud.google.com/alloydb/docs/instance-primary-failover)) | Extended; requires HA; result states the mode used |
| `DetachReplica` | RDS ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_ReadRepl.Promote.html)), Cloud SQL ([docs](https://docs.cloud.google.com/sql/docs/postgres/replication/manage-replicas)), Azure | Extended |
| `Switchover{planned\|forced}` | Azure "promote to primary", forced may lose data ([docs](https://learn.microsoft.com/en-us/azure/postgresql/read-replica/concepts-read-replicas-promote)); Cloud SQL Enterprise Plus ([docs](https://docs.cloud.google.com/sql/docs/postgres/intro-to-cloud-sql-disaster-recovery)) | Extended, never an alias of detach |
| `MajorUpgrade{to}` | In place on six, migration on Neon, absent on DSQL | Extended; mandatory pre-check; report replica, HA and PITR-chain effects |
| `Restart` | Meaningless on DSQL | Extended |
| `RotateCredentials` | RDS can manage the secret; DSQL uses IAM | Portable only for password auth |
| `Scale` | A declarative field change, not a command; Azure restarts | Field with transition metadata |
| `Stop/Start` | RDS and Aurora restart themselves after seven days ([docs](https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/USER_StopInstance.html)) | Extended; `maxDuration` published |

### Inferences
- Commands belong on traits, not on `PostgresDatabase`, so an imported native resource gets them too.
- A command that changes desired state (upgrade, switchover) must also update the declared spec, or reconciliation will fight it.

### Gaps
- Neon on-demand snapshots and CNPG credential rotation were not checked.

## Q5. How should consumers bind?

### Takeaway
Consumers reference a trait, not a kind, and request an access grant as its own resource. The grant, not the database, yields credentials.

### Cited Findings
- Service Binding standardizes `type`, `provider`, `host`, `port`, `uri`, `username`, `password`, `certificates`, `private-key` ([spec](https://servicebinding.io/spec/core/1.1.0/)). It has no entry for token-based login, which RDS, Cloud SQL, Azure and DSQL offer.
- Crossplane v2 removed native composite connection details; users now compose their own Secret ([guide](https://docs.crossplane.io/latest/guides/connection-details-composition/)).

### Inferences
```rust
trait SqlEndpoint<P> { writer: HostPort; reader: Option<HostPort>; ca: CaBundle; auth: Vec<AuthMethod>; }
enum AuthMethod { Password, CloudIamToken { issuer, ttl }, ClientCert }
struct DatabaseAccess { target: Ref<dyn SqlEndpoint<Postgres>>, role: AccessRole, principal: Ref<WorkloadIdentity>, accepts: Vec<AuthMethod> }
// status: Credential = SecretRef{version, expires} | TokenSource | Cert
```
- If `accepts` and the endpoint's methods do not intersect, admission fails before anything is built.
- Endpoint identity must be stable across failover, and change visibly on replacement or restore. Consumers watch the output rather than copy it.
- Separating the grant lets the target be a generic, concrete or externally created database.

### Gaps
- No precedent found that expresses password, cloud token and certificate login in one typed binding.

## Q6. Quick test on other kinds

### Takeaway
Load balancing (L7) and DNS records are good candidates. Object storage and queues need small contracts with strong Extended tiers. Clusters are marginal. IAM policy is a bad candidate; workload identity and access *intent* are workable.

| Kind | Evidence | Verdict |
|---|---|---|
| **Gateway / L7** | Proven by Gateway API | **Good.** Adopt its model |
| **DNS zone and records** | Record sets are a standard, yet ExternalDNS still needed `providerSpecific` string properties ([CRD](https://kubernetes-sigs.github.io/external-dns/latest/docs/sources/crd/)); Route 53 alias is "a Route 53–specific extension" ([docs](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/resource-record-sets-choosing-alias-non-alias.html)) | **Good** for records; routing policies provider-only; apex alias Extended |
| **Object bucket** | S3 versioning can only be suspended once enabled ([docs](https://docs.aws.amazon.com/AmazonS3/latest/userguide/Versioning.html)); Azure sets it per *storage account* ([docs](https://learn.microsoft.com/en-us/azure/storage/blobs/versioning-overview)); GCS toggles per bucket and offers S3 interoperability ([docs](https://docs.cloud.google.com/storage/docs/interoperability)). Kubernetes' COSI is still `v1alpha2`, pre-alpha ([repo](https://github.com/kubernetes-sigs/container-object-storage-interface)) | **Medium.** Bucket + access grant; publish the data protocol (S3, Azure Blob) as a trait parameter |
| **Queue** | SQS visibility up to 12 h ([docs](https://docs.aws.amazon.com/AWSSimpleQueueService/latest/SQSDeveloperGuide/quotas-messages.html)); a standard queue cannot become FIFO ([docs](https://docs.aws.amazon.com/AWSSimpleQueueService/latest/SQSDeveloperGuide/FIFO-queues-moving.html)); Pub/Sub ack deadline max 600 s, retention to 31 days, ordering per subscription ([docs](https://docs.cloud.google.com/pubsub/docs/subscription-properties)) | **Medium to weak.** No shared wire protocol; delivery semantics leak into code |
| **Kubernetes cluster** | Consumer protocol is identical, but Cluster API's managed-cluster mapping had to be reworked | **Medium.** `KubeconfigEndpoint` trait is strong; provisioning contract thin |
| **IAM** | AWS: union of identity and resource policies, intersected with boundaries and SCPs, explicit deny wins ([docs](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_policies_evaluation-logic.html)). Google: allow policies plus separate deny policies ([docs](https://docs.cloud.google.com/iam/docs/deny-overview)). Azure: customer-managed deny assignments are in private preview ([docs](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments)) | **Bad** for policy. A wrong translation is a security hole. Offer `WorkloadIdentity` and `Grant(principal, verb on typed resource)` compiled per cloud; keep raw policy concrete |

### Inferences
- The predictor is the consumer-side protocol: HTTP, DNS and Postgres wire work; queues and IAM have none.

### Gaps
- Container services (ECS, Cloud Run, Container Apps) were not researched.

## Q7. Do people want portability or consistency?

### Takeaway
Evidence favours a consistent typed experience per cloud. Portability matters for a minority, and mostly as an option: organization-level golden paths, regulation, and dev/test on cheaper implementations.

### Cited Findings
- CMA: under 1% switch per year; multi-cloud is more common but spend stays concentrated with one main provider, and feature and interface differences inhibit switching ([summary, paras 24–27](https://assets.publishing.service.gov.uk/media/688b20e6ff8c05468cb7b120/summary_of_final_decision.pdf)).
- Flexera (2026 report): multi-cloud keeps rising "but often unintentionally", from mergers, siloed teams or inherited architectures ([blog](https://www.flexera.com/blog/finops/flexera-2026-state-of-the-cloud-report-the-convergence-of-cloud-and-value/)). Vendor survey.
- Thoughtworks Radar put "generic cloud usage" on Hold in 2018, citing costly home-grown layers and lost features ([entry](https://www.thoughtworks.com/radar/techniques/generic-cloud-usage)). Old, but matches the Pulumi and Crossplane outcomes.
- Crossplane noted that an organization using only AWS may want the separation of concerns and not need portability ([design doc](https://github.com/crossplane/crossplane/blob/main/design/design-doc-composition.md)).
- Counter-signal: a 2023 Techstrong survey promoted by Linode reported 25% already moving workloads between providers ([page](https://www.linode.com/content/cloud-workload-portability-techstrong-research/)). Vendor-sponsored and read only as a search excerpt; it conflicts with the CMA figure, which measures switching provider, not moving some workloads.

### Inferences
- Order of value: (1) typed concrete kinds with uniform lifecycle, commands, import and references; (2) traits; (3) organization-defined portable kinds; (4) a *small* curated standard library such as `PostgresDatabase`. Shipping (4) first repeats Crossplane v0.x.
- Conversion by coding agents should target concrete kinds and trait mappings. Portable kinds need human semantic decisions. The stale google provider docs show conversion must read provider *source* and run behaviour tests, not parse documentation.

### Gaps
- No neutral 2026 data found on how often the same workload is deployed or failed over across clouds. Whether the 2026 Flexera report quantifies this was not verified.
