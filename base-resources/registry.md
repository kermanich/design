# Registry

*Linked pages and commits were read, with two exceptions: the re:Post thread was seen only as a search summary, and the lazy-loading paper comes from our [node notes](../research/node_runtime.md). Numbers marked (estimate) are ours. Nothing was tested.*

## 1. What it is, and what it is not

`Registry` is the installation's **durable store of images**: containers, their signatures and scan results, and kermanich's own packages. Normally there is one. The installer creates it and the platform team runs it. Application teams never write one; they write `image:` with a digest.

The three questions people mean by "registry" get three answers:

| Question | Answer | Owner |
|---|---|---|
| Where do images live for years? | `Registry` | this file |
| What lets a copy restart while every registry is down? | **holders**: nodes in each cell that keep a pinned copy and serve the others | node agent; the rules are here |
| Which images may run? | an `images` section in the namespace tree's **Guardrail**, where children can only tighten | the core; the rules are here |

**It is not a pull-through cache.** Such a cache contacts the public registry at the worst moment, when a node needs something new. The plan knows every digest, so we copy *before* the rollout. **Nodes never contact a public registry.** Cost: all copied images use storage, and a change to a new image waits for its copy.

It does not build images, and it does not store Maven or npm packages.

## 2. Contract

- [OCI distribution-spec 1.1.1](https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md): pull, push, tag list, and the referrers API, which lists what is attached to an image. Docker-format images are kept byte for byte, because converting them would change the digest.
- **Two limits for clients:** a version tag cannot be pushed twice, and `DELETE` is refused. Deleting goes through section 6.
- **Names in Git say where an image comes from, not where we fetch it.** `docker.io/library/nginx:1.29@sha256:…` stays as it is. The digest decides; the tag is for readers. Own images use our own domain, so no file ever names a cloud's host.

## 3. Example

What a team writes:

```yaml
image: images.example.com/shop/web:2.14.0@sha256:9f3c…
```

What the platform team writes, once:

```yaml
kind: Registry
name: main
spec:
  domain: images.example.com
  access:
    - {to: Identity/ci-shop, role: push, prefix: shop/}
  upstreams:
    docker.io: {login: Secret/docker-hub}
```

Which images may run, at the root of the tree:

```yaml
kind: Guardrail
name: images
spec:
  images:
    sources:                       # anything not listed is refused
      - match: "images.example.com/**"
        signedBy: {issuer: "https://token.actions.githubusercontent.com", subject: "repo:acme@123/*"}
      - {match: "docker.io/library/**", minAge: 3d}
    block: [known-exploited]
    exceptions:
      - {digest: "sha256:77ab…", reason: "vendor signs from March", until: 2027-03-01}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `domain` | host name of own images | required in production | planned migration; the old name keeps answering |
| `storage` | `Bucket` or `Volume` behind the engine | from the class | planned migration |
| `access` | who may `push` or `pull`, with an optional `prefix` | nodes pull what they are assigned | in place |
| `upstreams` | login and request limit per foreign registry | anonymous | in place |
| `platforms` | CPU types to copy | those of the installation's nodes | in place; adding one copies it first |
| `holders` | pinned copies per image and cell | 3, in different zones | in place |
| `keep` | `{versions: 5, days: 90}` after last use | as shown | in place. **Keeping less needs a signature** |
| `copies` | other registries that always get the same images | none | in place |

## 5. Classes

| Class | Implementation | Survives | `maxDataLoss` / `maxDowntime` | Idle footprint |
|---|---|---|---|---|
| `dev` | front + Distribution on a local `Volume` | process | everything / seconds | 70 MB (estimate) |
| `standard`, production on own nodes | 2 × (front + Distribution) on a `Bucket` | what the `Bucket` survives, at least a machine | none for a confirmed push / 10 s (estimate) | 150 MB, under 0.05 CPU (estimate) |
| `aws.ecr` | front + ECR | zone; region with `copies` | set by AWS | front, 40 MB (estimate) |
| `google.artifact-registry` | front + Artifact Registry | zone; region if multi-region | set by Google | same |
| `azure.acr` | front + ACR Premium, the only tier with geo-replication | zone; region with replication | set by Azure | same |
| `external` | a company registry we may only read | unknown; no promises | unknown | none |

**The front** is our own small stateless Rust proxy, in every class. It owns the address, checks [`Identity`](identity.md) tokens, refuses deletes and re-pushed tags, records pushes and adds the referrers API. Large downloads are redirected to the store. We need it because ECR has no domain names of our own ([users report](https://repost.aws/questions/QUn_MwE5MZSpGlvKKGsy05Jw/pull-ecr-images-from-eks-with-custom-vanity-domain) that it takes a proxy). Cost: one more part of ours in the push path.

### Engine

| Engine | Licence, state in December 2026 | Verdict |
|---|---|---|
| [Distribution](https://github.com/distribution/distribution) | Apache-2.0. 3.1.4 on 2026-12-08. CNCF sandbox. Maintainers from GitHub, GitLab, Docker, Microsoft and others | **Chosen for both grades.** No database. Each tag is its own object, so equal copies can write side by side |
| [zot](https://github.com/project-zot/zot) | Apache-2.0. 2.1.24 on 2026-12-06, monthly releases. CNCF sandbox | Close second, and it has the referrers API. But all tags of a repository sit in one `index.json`, guarded by a lock inside the process. From the code we conclude that two copies on one bucket can overwrite each other |
| [Harbor](https://github.com/goharbor/harbor) | Apache-2.0. 2.16.0 on 2026-11-10 | Needs PostgreSQL and Valkey, and [4 GB at least](https://goharbor.io/docs/install-config/installation-prereqs/). Its policy, users and scans would duplicate ours |
| [Quay](https://github.com/quay/quay) | Apache-2.0. 3.16.8 on 2026-12-07 | Needs a database. Quay.io [went down twice in May 2020](https://www.redhat.com/en/blog/about-the-quay.io-outage-post-mortem) when its database locked up |

What Distribution costs us: no referrers API, and clean-up only while nothing is written. The front solves the first by keeping each attachment under its own tag. We do not use the second. Its proxy mode stays off: until 3.1.2 (2026) it did not check fetched content against the digest.

The zone promises of the cloud classes are from general knowledge and must be checked before a class ships.

## 6. How it works on our own nodes

### From a tag to a running copy
1. **Before the commit**, the formatter or the built-in `ImageUpdate` workflow turns a tag into a digest. A bare tag fails the plan. No tag is looked up at sync time or on a node.
2. **The plan** checks source, age, signature, known vulnerabilities and CPU types. It also reports when a tag now points elsewhere. That changes nothing, but a moved *version* tag raises an alarm.
3. **The copier** starts once the image is allowed, usually before the merge. It copies image, signatures and bill of materials by digest, then **reads everything back through the front**.
4. **The core signs an admission record**: digest, namespace, source, policy version.
5. **The first rollout step** fills the holders. Only then does the first copy start.
6. **The node** checks the record and the digest. It needs no Sigstore, no scanner and no network outside the cell.

`ImageUpdate` follows a range such as `1.29.x` and opens a pull request with the new digest, its age and the scan difference. Own builds need no waiting time; `Promotion` raises them.

### Holders
- For each image the cell **needs**, three nodes keep the original compressed blobs. Needed means: running, the last stable version of each workload, every scheduled `Job`, and every step of a rollout in progress.
- Original blobs matter: nodes run from unpacked EROFS images, and the published digest cannot be rebuilt from those.
- Holders are exempt from disk clean-up. If one is lost, another node takes its place.
- A node asks holders first, then other nodes that just pulled the image, then the Registry. The holder list comes with the assignment.
- A holder serves a digest only to a node that shows a signed assignment for it, so private images stay private inside a cell.
- Size (estimate): 500 images of 300 MB are 150 GB, so 450 GB per cell, or 9 GB on each of 50 nodes.

We write this ourselves. Spegel focuses on [home labs and individual users](https://github.com/spegel-org/spegel) and shares only what a node's clean-up happens to leave. Dragonfly's manager needs a database and Redis.

### Starting with nothing
**Rule: no system image is ever needed *from* the Registry in order to start the Registry.**
- The installer is one signed archive with an OCI layout: core, `Bucket` engine, Registry, DNS, gateway.
- These images are loaded from disk and held on every control node, and never cleaned up. Upgrades load the new set first.
- **Air-gapped** is the same path. `image export` writes wanted images, signatures and scanner data to a disk, and `image import` reads them. The plan then refuses only digests that were never imported.

[Zarf](https://docs.zarf.dev/ref/init-package) breaks the same circle by sending a registry through the Kubernetes API in pieces. [Talos](https://docs.siderolabs.com/talos/v1.12/configure-your-talos-cluster/images-container-runtime/image-cache) serves images from the machine's disk, and we follow it. We found no first-hand post-mortem of this deadlock.

### Trust
| Where | What is checked | If the check cannot run |
|---|---|---|
| Plan | everything in the Guardrail | a new image is refused; one already admitted is fine |
| Copier | digest, signature again, read-back | the rollout does not start |
| Scheduler | CPU type, admission record present | the copy waits |
| Node | admission record, digest | the copy does not start |

- **Signatures:** Sigstore first, with bundles that verify offline against a stored trust root. Notation is accepted too, because ECR's managed signing uses it. The copier runs the `cosign` program, since [sigstore-rs](https://github.com/sigstore/sigstore-rs) does not verify attestations yet.
- **Scans:** by default only vulnerabilities known to be exploited block, and only for *new* versions. The rest is a report. "Not scanned" is shown as unknown, never as clean. Scanners get no credentials and no write access (section 10).
- **A new rule or a new vulnerability never stops what runs, and never blocks its restart.** Only `block` does.
- **Age** counts from when kermanich first saw the digest. Most registries give [no trustworthy date](https://docs.renovatebot.com/key-concepts/minimum-release-age/).
- **Derived images:** [`Config`](config.md) and [`Pod`](pod.md) want to add a layer. Only the core does that. Its admission record names the signed original, and policy is checked against the original.

### Credentials
- **Nodes** use their kermanich identity against the front and the holders. They hold no registry password.
- **Only the front and the copier** hold foreign credentials, short-lived and from the broker. ECR tokens last 12 hours, Google's one hour. They are renewed per blob, so long copies survive.
- **CI** pushes with its own OIDC token through an `external` [`Identity`](identity.md).

### Cleaning up
The only place that deletes images. When in doubt, it keeps.
1. **Keep list.** Each installation that shares the Registry stores a signed, dated list of needed digests in it: holders' images, `keep`, and everything pinned on `main`. Pulls by outsiders count as use for `keep.days`.
2. **Any list missing, unreadable or over 7 days old: nothing is deleted.** An installation leaves only by an explicit order.
3. **Copy, do not pick.** Kept images are copied into a new *generation*, a fresh root in the same `Bucket`, and read back. Then it becomes the active one. We never delete single layers, so a counting mistake cannot break a kept image.
4. **The old generation stays readable for 30 days.** Any read from it raises an alarm and stops the deletion.
5. Then the whole old root goes. If a run would drop over 30% of own images, it asks first.

Cost: up to twice the storage for 30 days, so it runs only when a third of the space is waste (estimate: every few months). The engine's own clean-up and all cloud lifecycle rules stay off; a rule found there is reported as drift. In clouds the same steps apply per image: ECR archives for 90 days before deletion, ACR blocks reads first, Artifact Registry uses a new repository.

### Large images and bursts
- 1,000 nodes × 10 GB = 10 TB. Two Registry copies with 25 Gbit/s each need about 27 minutes at best. With sharing, the Registry sends 30 GB to holders, and nodes pass pieces on: 1 to 3 minutes (estimate). Uber [reports](https://www.uber.com/blog/introducing-kraken/) 20,000 blobs of 100 MB to 1 GB in under 30 seconds with that method.
- **No lazy pulling.** It starts a program before its image is complete, so the running program needs the registry, against rule 10. A full parallel pull is also [faster when most of the image gets read](https://arxiv.org/abs/2607.06868).
- Model weights belong in their own image, mounted as data. A code change then does not move 10 GB.

**Several CPU types.** We pin the digest of the index, the list of per-CPU images, so one line works everywhere. Only `platforms` are copied; the index stays byte for byte, so signatures hold. ECR rejects an index with missing parts, so there we copy all of them.

## 7. Operations

| Day | Operation | Effect | Loses data? |
|---|---|---|---|
| 1 | create, `import` | creates; acts, status | no |
| 1 | `adopt` a company registry | `external` first, then copy and cut over | no |
| 2 | `prefetch` a digest into a cell | acts, status | no |
| 2 | `verify`: read and re-hash everything kept | acts, status. Monthly by default | no |
| 2 | `clean` | acts, status, by the signed `keep` rule | only outside `keep` |
| 2 | `undelete` | acts, while the old generation exists | no |
| 2 | `block` a digest | expiring claim at once, plus a pull request. `--stop-running` also stops copies | no |
| 2 | upgrade the engine | one copy at a time | no |
| 3 | `refill`: rebuild the store from all holders | acts, status | no |
| 3 | change the class | section 8 | no |
| 3 | delete images or the Registry | changes the spec | **yes, needs a signature** |

Deleting a *copied* public image also counts as losing data. The original may be gone.

## 8. Swapping the class

**Live**, because digests are the same everywhere.
1. Copy every kept image and its attachments to the new store; read back.
2. The front writes new pushes to both.
3. The front switches reads. `domain` does not change, so no file in Git and no CI job changes.
4. The old store stays readable for 30 days.

The copy takes time: ECR accepts [10 image writes per second](https://docs.aws.amazon.com/AmazonECR/latest/userguide/service-quotas.html), so 50,000 images need at least 83 minutes.

## 9. When things fail

| What | Effect |
|---|---|
| Public registry down, limited, or image deleted there | no effect on anything that runs or is within `keep`. New images wait |
| Registry or its `Bucket` down | copies restart and move to any node in the cell. New images wait, pushes fail |
| Control plane or Git down | copies restart on their node, as in [`Pod`](pod.md). Moving to another node waits for the control plane, never for an image |
| One or two holders lost | the third serves and is copied |
| All holders of an image lost | fetched from the Registry. If that is down too, alarm; running copies continue |
| Registry lost for good | `refill` brings back every needed version. Older ones need `copies` or a rebuild |
| Bad bytes in the store | the digest check fails. The next source is tried and `verify` repairs |
| Signature service down | stored bundles still verify. New builds cannot sign |
| Core's admission key stolen | it can admit anything, but whoever has it already controls the core |

**Limit:** Fargate and Cloud Run pull with the cloud's own puller. Holders and the node check do not exist there. While the cloud's registry is down, a lost copy stays lost, and the plan says so.

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| A 7-day ECR rule deleted images that running services still named. During a deploy pause, tasks could not be replaced and a web app was down for two hours. Elsewhere ECS had pinned a digest that the rule deleted, while the tag still worked | [Latitude 2026](https://status.latitude.so/incident/866549), [ECS account](https://yehudacohen.substack.com/p/a-tale-of-ecs-service-stability) | Never delete by age or tag. The keep list comes from what runs |
| Docker Hub was down or failing for about 12 hours because AWS us-east-1 was. In 2021 running AWS containers survived, but failed ones could not be restarted | [Docker 2025](https://www.docker.com/blog/docker-hub-incident-report-october-20-2025), [AWS 2021](https://aws.amazon.com/message/12721/) | Holders inside the cell, not just a registry nearby |
| Docker Hub allows 100 anonymous pulls per 6 hours and address. Bitnami moved its images away in 2025; a restarted node then could not pull them | [limits](https://docs.docker.com/docker-hub/usage/pulls/), [CircleCI notice](https://support.circleci.com/hc/en-us/articles/39575534247195-Bitnami-Legacy-Repository-Migration-CircleCI-Server) | Copy before the rollout, one client with one login. Copies of public images count as data |
| Kubernetes had to move all users off `k8s.gcr.io`, because only an own domain let it change what is behind the name | [KEP-3000](https://www.kubernetes.dev/resources/keps/3000/) | Own domain and front from the first day, also in clouds |
| Attackers pushed bad versions of the scanner Trivy to three registries, live for 3 and about 10 hours. Users of digests were safe | [advisory 2026](https://github.com/aquasecurity/trivy/security/advisories/GHSA-69fq-xp46-6x23) | Digests only, 3 days minimum age, scanners without credentials |
| A policy webhook stopped answering during an upgrade. API writes failed, nodes were repaired in a loop, all tenants lost service | [Jetstack](https://jetstack-website.pages.dev/blog/gke-webhook-outage) | No policy service on the start path. The decision travels as a signed record |
| With a signature policy on, a mirror without the signatures stops OpenShift's own version operator from moving to a new node | [OKD 4.20](https://docs.okd.io/4.20/nodes/nodes-sigstore-using.html) | Signatures are copied with the image. Policy is not checked again at restart |
| Distribution on Swift, which is only eventually consistent, served blobs of the right size with the wrong hash and blocked deployments | [Wikimedia T390251](https://phabricator.wikimedia.org/T390251) | `Bucket` must be strongly consistent. Read-back, and `verify` |
| A change to GitLab's registry let pushes succeed while pulls failed with "blob unknown", for 4,663 customers | [GitLab 14263](https://gitlab.com/gitlab-com/gl-infra/production/-/issues/14263) | "Pushed" counts only after reading back |
| AWS Lambda calls clean-up "uniquely risky", gave up counting references, and copies live data into new roots. A read from an expired root stops deletion | [paper, section 3.4](https://arxiv.org/abs/2305.13162) | Our generations are this method |
| zot's clean-up took storage errors for "missing" until a 2026 fix. It deletes untagged images by default, and Azure warns that its own rule does that to digest users | [zot #4514](https://github.com/project-zot/zot/pull/4514), [Azure](https://learn.microsoft.com/en-us/azure/container-registry/container-registry-retention-policy) | Engine clean-up off. Every kept digest gets a tag of ours |
| With GKE image streaming, a restart of its helper can leave running containers with "stale file handle" | [Google](https://docs.cloud.google.com/kubernetes-engine/docs/how-to/image-streaming) | No lazy pulling |

We looked for a public case of Harbor deleting images in use and found none.

## 11. Prior art read

| Source and commit | What we take | What we do differently |
|---|---|---|
| kubernetes `1218fe6f2048`, `pkg/kubelet/images/image_gc_manager.go` | clean by disk level (85% down to 80%) | it removes any unused image, also the one to return to. Ours are pinned |
| kubernetes, `plugin/pkg/admission/imagepolicy/admission.go` | the fail-open or fail-closed choice is explicit | no web call; signed record |
| enhancements `c8f520d67403`, KEP-2535 and `pkg/kubelet/images/pullmanager` | a cached image is not free for every tenant | right to use comes with the assignment. The KEP's always-pull puts the registry "in the critical path" |
| enhancements, KEP-4412 | pull with the workload's identity | nodes use their own. The KEP notes that pulls longer than the token's life can fail |
| enhancements, KEP-1734 | promotion of images by pull request | by digest, with the workload change |
| containerd `4480c2277912`, `docs/hosts.md`, `docs/image-verification.md` | a public mirror must never turn a tag into a digest | its verifier allows everything if its directory is missing; ours refuses |
| distribution `554c46385573`, `registry/storage/paths.go`, `garbagecollect.go` | one object per tag | its mark-and-sweep needs a read-only registry; we do not run it |
| zot `bbe470d01172`, `pkg/storage/imagestore/imagestore.go`, `pkg/cluster/cluster.go` | partial index that keeps its digest | no repository owned by one server |
| harbor `f962686769fc`, `src/jobservice/job/impl/gc/garbage_collection.go` | dry run, safety window | it deletes untagged images by default |
| spegel `3f57f7ef831f`, kraken `84014afb4e05`, `docs/ARCHITECTURE.md` | nodes serve nodes; a few fixed seeders | seeders are guaranteed, not luck |
| tf-aws `2e4ba701d503`, `internal/service/ecr/repository.go` | refuses to delete a repository with content | same, plus a signature |
| tf-google `e0751db135cc`, `resource_artifact_registry_repository.go` | cleaning has a dry run | always shown in the plan |

## 12. Hardest problems and cost

1. **A complete keep list.** A forgotten user of a shared Registry is the one way to lose an image that is needed. The 30-day alarm is the safety net.
2. **Sharing between nodes without hurting them:** limits on upload and disk, sources in the same zone, no storm when a holder dies.
3. **Attachments on an engine without the referrers API.** Our front must behave exactly as the specification says, for `cosign`, Notation and others.
4. **The front tempts us to write a whole registry.** It must stay a proxy.

Effort (estimate): front and copier 2–3 person-months, holders and sharing 3–4, cleaning 2, each cloud class under 1.

## 13. Needs from others

- **Node design (does not exist yet):** the image store, pins, sharing between nodes, checking the admission record. Pins must count in disk planning.
- **`Bucket`:** strong consistency, server-side copy, and a start that does not need the Registry.
- **`Identity`:** tokens for the front as audience, outside issuers for CI, and broker credentials for ECR, Google and Azure.
- **Core:** a signing key for admission records; an `images` section in Guardrail; the list of needed digests per cell.
- **`Service`, `StatefulService`, `NodeService`, `Job`:** which versions they may return to, and a rollout step "holders filled". [`Service`](service.md) says that with the registry down, new copies start only where the image already is; with holders, that is any node in the cell.
- **`Domain`:** name and certificate for the front, and a bootstrap certificate for the first start.

## 14. Open questions

1. **Nobody owns images on nodes.** The README's ownership list names neither `Registry` nor the node's image store. *Recommended:* add a `Node` design that owns the store and the sharing; `Registry` owns the durable copy and cleaning.
2. **Should `Registry` stay in the list of base resources?** It is infrastructure of the installation, not something an application `uses`. *Recommended:* keep it, because the class swap fits well, but mark it "one per installation, created by the installer".
3. **Are unlisted sources refused by default?** Strict is safer, open is easier to start with. *Recommended:* refuse in namespaces marked production, allow with a report elsewhere.
4. **Is our own front worth it?** Without it, the ECR host name and its 12-hour login reach every CI job, and a swap touches all of them. *Recommended:* yes, limited to the tasks in section 5.
5. **May `Service` run on Fargate or Cloud Run and still count as production?** Rule 10 fails there when the cloud's registry is down. *Recommended:* yes, but the plan must show the missing promise.
