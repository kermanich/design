# Config

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

`Config` is a named, versioned set of settings that workloads receive as files or environment variables.

**It is the exception.** Settings belong inline in the workload, in the `env` and `files` of its `Pod` template. Git already versions them, and one commit then changes program and settings together. A separate object is justified in two cases only:

1. **One owner changes it for other people's workloads**, without a merge from each of them. Examples: a company CA bundle, shared rate limits.
2. **It must change without restarting the program.** Examples: a kill switch, a log level.

Other kinds of sharing need no object:

| You want | Use |
|---|---|
| The same settings in dev, staging and production | a package that each target pins |
| The same value in five services of one team | a value in the package, written inline into each service |
| One change for 200 services of many teams | `Config` |
| A switch that works within a minute | `Config` with `onChange: reload` |

**It is not:**
- for passwords, tokens or keys. Those are `Secret`, and so is any file that contains one.
- a feature-flag service (section 6).
- for data above 1 MiB, or data a machine rewrites all day. Mount an OCI image by digest, or read a `Bucket` or `Stream`.

## 2. Contract

- **Files:** read-only, complete before the first process starts, with fixed content for the life of the copy unless the consumer asked for `reload`.
- **Environment variables:** UTF-8 strings, fixed at start. Linux limits one string to 32 pages, normally 128 KiB ([execve(2)](https://man7.org/linux/man-pages/man2/execve.2.html)).
- **Schema:** JSON Schema 2020-12.
- Files and variables of one copy always come from the same version.

## 3. Example

The normal case has no `Config` object:

```yaml
kind: Service
name: checkout
spec:
  pod:
    containers:
      main:
        image: registry.internal/checkout@sha256:ab12…
        env: {LOG_FORMAT: json}
        files:
          /etc/checkout/app.yaml:
            data:
              paymentTimeout: 2s
              db: {host: {from: Postgres/orders, key: host}}
  uses:
    - {ref: Postgres/orders, as: DB}
    - ref: Config/shop-switches
      at: /etc/checkout/live            # files; `as: PREFIX` would give variables
      onChange: {reload: {http: "POST :9000/reload"}}
```

The object, for settings that change live:

```yaml
kind: Config
name: shop-switches
spec:
  files:
    switches.yaml:
      data: {payByInvoice: true, logLevel: info}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `values` | typed settings that become variables | none | new version |
| `files.<name>.data` | typed content, written as YAML, JSON, TOML or INI according to the file name | – | new version |
| `files.<name>.text`, `.bytes` | content delivered exactly as written. No templating | – | new version |
| `files.<name>.schema` | JSON Schema, for programs whose image brings none | the image's schema | checked again, no rollout |
| `rollout.first` | consumers that go first | chosen by the system | next rollout |
| `rollout.maxAtOnce` | share of consumers changing together | 10% | next rollout |
| `notSecret` | paths the secret check got wrong, each with a reason | none | no rollout |

On the consumer, owned by `Pod`:

| Field | Meaning | Default |
|---|---|---|
| `as` / `at` | variables with a prefix / files in a directory | one is required |
| `only` | the keys or files this workload reads | all |
| `onChange` | `rollout`, or `reload` by `http`, `signal` or `watch` | `rollout` |
| `version` | stay on this version | follow |

- A change to a key outside `only` does not touch the consumer.
- Two sources for one variable name fail the plan. Kubernetes lets the later one win without a word (`kubelet_pods.go`, section 11).
- A file or key set that becomes empty is refused unless the spec says `empty: true`.
- `onChange: reload` with `as` is refused. A running program cannot receive new variables.

## 5. Classes

`Config` has no class. The core stores it and the workload's class delivers it, so it makes no availability promises of its own.

| Workload runs on | Variables | Files | `reload` | Plan limit |
|---|---|---|---|---|
| Own nodes, `dev` and `production` | set at start | bind mounts | yes | 1 MiB per version, 128 KiB per variable |
| AWS ECS | in the task definition | extra image layer | becomes a rollout | [64 KiB per task definition](https://docs.aws.amazon.com/general/latest/gr/ecs-service.html) |
| Google Cloud Run | in the revision | extra image layer | becomes a rollout | [1,000 variables, 32 KB each](https://docs.cloud.google.com/run/quotas) |
| Azure Container Apps | in the revision | extra image layer | becomes a rollout | to be measured |

**Extra image layer:** kermanich adds one layer with the files to the program's image and pushes the result to the `Registry` near the workload. It works the same on all three clouds, can place a single file in an existing directory, and is versioned by digest. We rejected the clouds' own ways because each one can change under a running version (section 10). Cost: the digest that runs is not the digest the author signed. kermanich must record both and attest the link between them.

**Footprint:** no process of its own. On a node, the bytes of each version in use once, however many copies use it.

## 6. How it works

### Versions
- Every content change creates an immutable version, stored by the hash of its content.
- A workload version is its template plus the exact `Config` versions it uses. The pair rolls out and goes back together.
- A version stays while any workload runs it or could go back to it, and the last five proven versions always stay. The reference is typed, so there are no hashed names and nothing to clean up by guessing.

### One change, 200 services
Merging a new version does not touch the consumers directly. It starts **one workflow run** that moves consumers group by group:

1. One consumer, then 10, then up to `maxAtOnce`.
2. Each consumer does its own normal rollout with its own checks and watch period. The run writes "use version 15" and nothing else.
3. A consumer in the middle of another rollout is skipped and visited later, so two changes are never tested as one.
4. **The first failure stops the run.** That consumer goes back. Consumers that passed stay on the new version. A person then excludes the failing one and resumes, or reverts for everyone.

With 20 at a time and 15 minutes each, 200 services take about 3 hours *(estimate)*. That is right for a CA bundle and wrong for a kill switch, hence the live path. Other installations are not reached: there, the package pin and `Promotion` do this job.

### The live path
A consumer opts in by saying how its program reloads. One that did not opt in gets a rollout from the same change. Then:

| | Normal | `--urgent` |
|---|---|---|
| Stages | 1 copy → 10% → 50% → all, over 10 minutes *(estimate)* | 1 copy → 10% → all, 15 seconds each *(estimate)* |
| Goes back by itself on | any failed check or missing data | crash, refused reload, failed cold start |
| Watch afterwards | 10 minutes | 15 minutes |

- **No path skips the first copy.**
- **Cold start check:** one extra copy starts with the new version. Otherwise a value that breaks startup stays hidden until the next node failure restarts everything.
- **Urgent changes ignore general metrics when deciding to go back.** In an incident the metrics are bad already, and going back would undo the fix.
- `http` reports whether the program accepted the value. `signal` and `watch` do not, so the status says "delivered, not confirmed".
- The program must keep its old settings if it refuses the new ones. We can ask for that, not enforce it.

### Schema
- A program ships its JSON Schema as an OCI artifact attached to the image digest through the [referrers API](https://github.com/opencontainers/distribution-spec/blob/main/spec.md). `kermanich schema push` creates it.
- The plan checks a `Config` against the schema of **every** consumer. Unknown keys fail, because a typing error is the most common mistake *(our judgement)*.
- No schema gives a plan line "not checked". A `reload` consumer must have one.
- **The program's own check**, such as `nginx -t`, runs as the first rollout step in a sandbox without network. It does not run in the plan, because then opening a pull request would execute its image in production.

### Environments and the final value
CUE packages supply defaults and the target overrides them. Layering ends before the core, which receives finished data and the origin of each value. Maps merge by key; lists and `text` are replaced whole. The plan shows results, not layers:

```
~ Config/shop-switches   version 14 → 15
    switches.yaml
      payByInvoice  true → false     targets/prod-eu/switches.cue:4
      logLevel      info             packages/shop@9f8e7d switches.cue:9
    size 61 B → 62 B
  schema   ok: checkout@ab12, refunds@cd34   not checked: legacy-api
  reaches  3 workloads: 2 reload, 1 restarts (legacy-api)
```

The plan warns when the size grows by more than half.

### Values from other objects
- A program that reads variables needs only `uses`. For a program that wants one file, write `{from: Postgres/orders, key: host}` in `data`.
- Addresses belong to kermanich and are known in advance, so the plan shows the real value, marked *exact*.
- `from` never accepts `username`, `password`, a private key, or a `uri` that contains them. The file then has to be a `Secret`.
- `text` has no placeholders. Build the text in CUE. This costs some comfort and avoids a template language inside the system.

### Pasted secrets
1. **By type:** a schema field marked `writeOnly` accepts only a `Secret` reference. This is the reliable check.
2. **By pattern:** known token formats and private keys, using the rules of [Betterleaks](https://github.com/betterleaks/betterleaks) (MIT) as data. A match blocks; random-looking text only warns.
3. Both run in the commit hook, in the pull request check and in the API. Plans, errors and the audit log show the path, never the value.

Only the hook acts before the value reaches Git. If a later check finds it, the message says the secret has leaked and must be rotated.

### Feature flags
**Out of scope:** rules per user, percentages of users, experiments. Those are decided inside the program for each request. **In scope:** a switch with the same value for everybody. Teams that need more can run flagd, which [watches a local file](https://flagd.dev/reference/sync-configuration/), and deliver that file as a live `Config`.

### On our own nodes
- The agent has one stream for all its assignments, not one watch per object. It fetches bytes by hash, checks them, and keeps them on disk until no copy needs them.
- Fixed files are bind-mounted one by one, so they can sit next to files from the image.
- Live files use the directory layout of Kubernetes: a `..data` link replaced in one atomic rename. Programs that watch ConfigMaps work unchanged.

## 7. Operations

No operation loses data outside Git, so none needs a signature.

| Day | Operation | Effect |
|---|---|---|
| 1 | create; import a ConfigMap (Kustomize hash names and `envFrom` are resolved, single-use ones become inline) | changes the spec |
| 2 | edit by merge | changes the spec |
| 2 | `set payByInvoice=false --urgent --for 4h`: works without Git and opens the matching pull request | holds an expiring claim |
| 2 | `resume`, `exclude`, `stop` a run | changes only status |
| 2 | `rollback` to a proven version | expiring claim plus pull request |
| 2 | `consumers`: who uses which version, and who lags | reads |
| 3 | `inline`: fold a single-use `Config` into its workload | changes the spec |
| 3 | `to-secret`: move a value out, with a reminder to rotate it | changes the spec |
| 3 | delete: refused while a workload uses it | changes the spec |

**An expiring switch is dangerous:** silent expiry would turn the broken feature on again. So kermanich warns the owner beforehand, and expiry is itself a staged live change with normal checks.

## 8. Swapping the class

There is none to swap. If a workload moves between nodes and a cloud, the same version follows it. The plan says when `reload` becomes a rollout: a kill switch then takes minutes instead of seconds.

## 9. When things fail

| Failure | Result |
|---|---|
| Control plane down | Programs keep running. A restarted copy uses the bytes on its node. **No switch can be changed.** |
| Git down | `set` still works |
| `Route`, `Domain` or sign-in down | `set` still works with a local operator credential on the installation's own address |
| Registry down | Schema shown as "not checked"; live changes wait unless `--urgent` |
| Content missing, unreadable or wrong hash | The old version stays, or the copy does not start. Never an empty file |
| Newer change during a run | The run restarts at stage one, next to the last proven version |

## 10. What operating this has taught others

We found no well-documented company post-mortem about a ConfigMap edit. The Kubernetes evidence is mostly issues and documentation; the outages come from cloud and network operators.

| What happened | Source | What it changed here |
|---|---|---|
| Configuration pushes triggered 31% of outages in Google's sample of thousands of post-mortems, binary pushes 37% | [SRE Workbook](https://sre.google/workbook/postmortem-analysis/) | Settings use the same rollout as code |
| A ConfigMap edit reaches the files of all Pods within about a minute, so one bad edit can quickly break a whole application. Variables and `subPath` mounts do not update | [KEP-1412](https://github.com/kubernetes/enhancements/tree/master/keps/sig-storage/1412-immutable-secrets-and-configmaps); [docs](https://kubernetes.io/docs/concepts/configuration/configmap/) | Immutable versions. Files and variables change together |
| "Facilitate ConfigMap rollouts" has been open since 2016. It calls collecting unused ConfigMaps "the hard part" | [#22368](https://github.com/kubernetes/kubernetes/issues/22368) | Typed references decide what is kept; no hashed names |
| Reloader restarts every workload that refers to a changed ConfigMap. Its README describes no order between workloads | [README](https://github.com/stakater/Reloader) | One staged run across consumers, stopping at the first failure |
| One watch per ConfigMap used up 250 streams per kubelet connection. Nodes went NotReady and 400 jobs took 60 minutes instead of 10 | [#74412](https://github.com/kubernetes/kubernetes/issues/74412) | One stream per node |
| A badly formatted `aws-auth` ConfigMap can lock you out of an EKS cluster. AWS deprecated it in favour of a typed API | [EKS docs](https://docs.aws.amazon.com/eks/latest/userguide/auth-configmap.html) | Schema check in the plan; kermanich's own settings are never a `Config` |
| Cloudflare, November 2025: a generated file doubled in size, passed a fixed limit, and crashed proxies everywhere | [post-mortem](https://blog.cloudflare.com/18-november-2025-outage/) | Size in the plan; machine-written settings get the same checks |
| Cloudflare, December 2025: a switch sent through a channel without stages hit an old bug. 28% of HTTP traffic, 25 minutes | [post-mortem](https://blog.cloudflare.com/5-december-2025-outage/) | `--urgent` is faster, never unstaged |
| Cloudflare, July 2019: a rule reached the world in seconds. The global off switch was hard to use, because sign-in depended on the failing network | [post-mortem](https://blog.cloudflare.com/details-of-the-cloudflare-outage-on-july-2-2019/) | `set` needs no Git, `Route` or `Domain` |
| Azure Front Door, October 2025: crashes came after about 5 minutes, stages advanced after about 1. The bad version became "last known good" | [review](https://azure.status.microsoft/en-us/status/history/?trackingId=YKYN-BWZ) | Longer normal stages; proven only after the watch; five versions kept |
| Google Cloud, June 2025: a policy with blank fields was copied worldwide within seconds | [report](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW) | Empty content is refused unless declared |
| CrowdStrike, July 2024: the validator passed the bad file, because it expected 21 inputs and the program supplied 20 | [root cause analysis](https://www.crowdstrike.com/wp-content/uploads/2024/08/Channel-File-291-Incident-Root-Cause-Analysis-08.06.2024.pdf) | A schema is not enough: the program's own check and a first copy come too |
| Azure secrets live outside revisions. Cloud Run reads mounted secrets at access time. ECS fetches variable files from S3 for each task | [Azure](https://learn.microsoft.com/en-us/azure/container-apps/manage-secrets), [Google](https://docs.cloud.google.com/run/docs/configuring/services/secrets), [AWS](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/use-environment-file.html) | Extra image layer instead of the native mounts |
| Parameter Store allows 40 reads a second by default, shared by three calls | [AWS quotas](https://docs.aws.amazon.com/general/latest/gr/ssm.html) | Programs never fetch settings at start; we deliver them |

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| kubernetes `1218fe6f`, `pkg/volume/util/atomic_writer.go` | the `..data` layout and atomic rename | only for live files |
| same, `pkg/kubelet/kubelet_pods.go`, variables | a prefix per source | collisions fail the plan |
| same, `pkg/apis/core/types.go:7123` | the 1 MiB limit | larger data is an image mount, which Kubernetes made stable in 1.36 (`kube_features.go`) |
| enhancements `c8f520d6`, KEP-1412 | immutability | always on, not an option |
| enhancements `c8f520d6`, KEP-3721 (variables from a file) | nothing | a file written at start never appears in a plan |
| [AWS AppConfig strategies](https://docs.aws.amazon.com/appconfig/latest/userguide/appconfig-creating-deployment-strategy-predefined.html) | stages, watch time, return on alarm. Its recommended strategies deploy over 20 to 30 minutes, then watch for 10 to 30 | our normal path is shorter because single copies are checked; no "all at once" |
| [Facebook's Configerator](https://blog.acolyer.org/2015/10/16/holistic-configuration-management-at-facebook/) (read as a summary, not the paper) | validators, test phases, a copy on local disk | no separate distribution system |
| tf-google `e0751db1`, tf-azurerm `0c50f4d4`, aws-api-models `fb6d69ae` | which volume types each cloud offers | none is a plain versioned file |

## 12. Hardest problems and cost

1. **The shared rollout**: 200 consumers, some busy, some failing, some pinned to old versions. Most of the work is here, and it belongs in the simulator first.
2. **Faults slower than the stages.** A crash after five minutes, as at Azure, would stop the normal path at about 10% of copies. `--urgent` would have reached all of them.
3. **Programs that reload badly.** Many apply half of a new file. The cold start check finds bad values, not bad reload code.
4. **Adoption of schemas.** Until images carry them, most plans say "not checked".

Cost *(estimate)*: the rollout-only version is small once `Service` rollouts exist. The live path and the cloud layer are each about as much work again.

## 13. Needs from others

- **`Pod`:** inline `env` and `files` with `data`, `text` and `bytes`; `at`, `only`, `onChange` and `version` on `uses`; mounting an OCI image as a volume.
- **`Service`, `StatefulService`, `NodeService`, `Job`:** record exact `Config` versions in the workload version, and report "busy rolling out" and "proven". A running `Job` is never changed; the next run gets the new version.
- **`Secret`:** whole files that mix secrets with ordinary settings.
- **`Registry`:** attached artifacts, adding a layer, and an attestation from the new digest to the signed one.
- **`Telemetry`:** checks per copy, so one copy can be compared with the rest.
- **Core:** content stored by hash outside the object rows, the origin of each value kept through layering, and a workflow that repeats over the users of an object.

## 14. Open questions

1. **Keep `Config` as its own kind?** Without it, inline settings and packages cover most needs. Recommended: keep it, document inline as the normal way, and have the plan suggest `inline` for a `Config` with one consumer and no `reload`.
2. **The README says a new version always rolls out like a workload version.** The live path breaks that. Recommended: allow this one exception, only for consumers that declare `reload`.
3. **Extra image layer or a helper container that writes the files?** The helper leaves the signed image untouched, but hides the target directory and adds a container to each copy. Recommended: the layer, if `Registry` can attest it.
4. **Should one failing consumer stop the run for everyone?** It can hold up 199 healthy services. Recommended: yes by default, because `exclude` and `resume` are one command each, while carrying on could break many services before anyone looks.
5. **Build the live path in the first release?** Recommended: no. Ship rollout only, then add live on our own nodes, where it is worth most.
