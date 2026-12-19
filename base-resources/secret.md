# Secret

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

A `Secret` is a named set of values that must not be readable in Git, a plan or a log. Git holds the rule for getting the value and the list of who may use it. The value lives encrypted in kermanich's own store, or in a cloud's store.

**Use fewer of them.** `Identity` gives a workload a short-lived credential that needs no rotation and no storage. A `Secret` is for what cannot do that: third-party keys, programs that only take a password, encryption keys of applications. When a value looks like a cloud access key, the plan suggests `Identity`.

**It is not:**
- for credentials of data resources. `Postgres` owns its passwords and uses the same machinery (section 6), without a `Secret` object.
- for certificates. `Domain` owns those.
- a service that programs call. There is no "get secret" API for workloads.

**What Kubernetes got wrong, and what the add-ons solved and broke:**

| | Solves | Leaves open or breaks |
|---|---|---|
| Kubernetes Secret | one object, sent only to nodes that need it, memory-only files | Unencrypted in etcd by default. Anyone who can create a Pod in the namespace can read every Secret in it ([docs](https://kubernetes.io/docs/concepts/configuration/secret/)). Base64 looks like protection and is none. No versions, no rotation |
| External Secrets Operator | the value's home is a real store | Copies it back into a Kubernetes Secret, polls, and needs rights across namespaces |
| Secrets Store CSI driver | no copy in etcd | Pods cannot start when the store is down. Variables only work by copying into a Secret again ([KEP-2907](https://github.com/kubernetes/enhancements/tree/master/keps/sig-auth/2907-secrets-store-csi-driver)) |
| Sealed Secrets, SOPS | everything is in Git | Ciphertext stays in history forever, so one leaked key opens all of it, and one lost key loses all of it |

## 2. Contract

- **Files**, the default: memory-only, never swapped (`tmpfs` with [`noswap`](https://www.kernel.org/doc/html/latest/filesystems/tmpfs.html)), complete before the first process starts, readable only by the container's user.
- **Environment variables**, on request. They leak: child processes inherit them, and crash reports and debug pages print them. Many programs and charts accept nothing else, so they are allowed and the plan marks them.
- **Versions** are numbered and never change. 64 KiB per version, as in AWS and Google; the plan refuses more than 25 KB for Azure.
- Connection keys follow the Service Binding names from the README.

## 3. Example

```yaml
kind: Secret
name: stripe
spec:
  source: {import: {keys: [api-key]}}     # a person supplies it
  access: [{to: Service/shop, role: read}]
---
kind: Secret
name: session-key
spec:
  source: {generate: {keys: {key: {bytes: 32}}}}
  access: [{to: Service/shop, role: read}]
  onLoss: reissue
---
kind: Service
name: shop
spec:
  uses:
    - {ref: Secret/stripe, at: /secrets/stripe}    # files
    - {ref: Secret/session-key, as: SESSION}       # SESSION_KEY; the plan marks it
```

The first value goes in from a terminal prompt, never as an argument:

```
$ kermanich secret set Secret/stripe --key api-key
Value (hidden):
Stored as version 1. Waiting for merge of the pull request that declares it.
```

The tool encrypts the value for the installation before sending it, so the API and its logs only see ciphertext. It can be sent before the merge. If it is missing at the merge, only workloads that need it wait, and running copies are not touched.

**In a plan:**

```
~ Secret/stripe   version 7 -> 8, set by a person on 2026-12-18. Value not shown
~ Service/shop    rolls out because of Secret/stripe (6 copies)
! Secret/mailgun  has no value yet. Service/mailer will wait
```

No value, length, hash or "same as before". A hash of a short password can be guessed offline, and a pull request keeps it forever. The store itself can compare two values for someone who may read both.

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `class`, `requires` | see README | namespace | live, section 8 |
| `source.generate` | `bytes`, `password` with length and characters, or `keypair` | | applies from the next rotation. It never replaces an existing value |
| `source.import` | key names a person fills in | | a new key waits for its value |
| `source.external` | store, path and optional version in AWS, Google, Azure, or the Vault KV v2 API (Vault, OpenBao) | | new version, rollout |
| `source.compose` | a whole file built from ordinary settings plus keys of other secrets, as typed data without a template language | | new version, rollout |
| `access` | workloads and resources that may use it, with the role `read` | nobody | in place. Removing a reader that still uses it fails the plan |
| `onLoss` | `reissue`: a lost value can be replaced by a new one. `dataLost`: something is encrypted with it | `dataLost` | in place |
| `rotation` | `every`, `overlap`, `issuer` | no schedule | in place |
| `keepDeleted` | how long a deleted version can be recovered | 30 days | in place. Shortening it needs a signature |
| `provider` | typed: AWS KMS key and replica regions, Google replication, Azure vault | | often fixed at creation |

**Both sides must agree.** The workload says `uses`, the secret names the workload in `access`. Changing `access` is a separate permission from changing workloads. This closes the Kubernetes hole, except for one part that cannot be closed: whoever can change the program of `Service/shop`, or open a session in it, can read what it receives. The plan names the secrets a new image will get, and a session counts as a read in the audit log.

## 5. Classes

| | `dev` | `standard` (production, no cloud) | `aws` | `google` | `azure` |
|---|---|---|---|---|---|
| Value lives in | own store | own store, 3 or 5 members | Secrets Manager | Secret Manager | Key Vault |
| Root key | file on the same disk | split over members' TPMs, plus people | KMS | Google-managed or Cloud KMS | Key Vault |
| `survives` | process | machine; zone with members in 3 zones | zone; region with replicas | region (automatic replication) | zone; region read-only, after hours |
| `maxDataLoss` | 0 for a crash | 0 | not stated by AWS | not stated | 0 for a zone, some for a region |
| Downtime of running copies | 0 | 0 | 0 | 0 | 0 |
| Deleted version recoverable | 30 days | 30 days | 7–30 days | only with delayed destroy switched on | 7–90 days |
| Footprint *(estimate)* | 2 MiB in the core | 10–20 MiB per member | 0 | 0 | 0 |

Sources: [AWS quotas](https://docs.aws.amazon.com/secretsmanager/latest/userguide/reference_limits.html) and [deletion](https://docs.aws.amazon.com/secretsmanager/latest/userguide/manage_delete-secret.html), [Google replication](https://docs.cloud.google.com/secret-manager/docs/choosing-replication) and [destroy](https://docs.cloud.google.com/secret-manager/docs/destroy-secret-version), [Azure reliability](https://learn.microsoft.com/en-us/azure/reliability/reliability-key-vault) and [soft delete](https://learn.microsoft.com/en-us/azure/key-vault/general/soft-delete-overview). The AWS zone promise is our reading of a regional service; its resilience page gives no number.

Delivery is the same in every class, so a program cannot tell them apart.

### Why our own store and not OpenBao

| | OpenBao | Own encrypted table in the core's store |
|---|---|---|
| Licence | MPL-2.0. Vault itself [moved to BUSL 1.1](https://hashicorp.com/blog/hashicorp-adopts-business-source-license) in 2023, which does not fit our product | Apache-2.0 |
| Health | Good: community project under OpenSSF, 9.7k stars, four minor releases in 13 months, 2.7.4 on 2026-12-17. Only the newest minor gets fixes ([dates](https://endoflife.date/openbao)) | ours to maintain |
| Security record | About 25 security fixes in 2026 up to 2.6.2, four of them for access across namespaces ([changelog](https://raw.githubusercontent.com/openbao/openbao/v2.6.2/CHANGELOG.md)) | less code, but not yet reviewed by anyone |
| What it adds | a second Raft cluster, second identity system, second policy language, second audit log, second unlock | one more table, one small process |
| What we would use | about a tenth: key-value with versions | all of it |
| Memory | HashiCorp sizes a small Vault server at 8–16 GB ([guide](https://developer.hashicorp.com/vault/tutorials/day-one-raft/raft-reference-architecture)); nothing comparable found for OpenBao | 10–20 MiB *(estimate)* |

**Decision: our own.** The core already decides who runs what and already replicates and backs up. What is missing is envelope encryption, a solved problem with standard algorithms. OpenBao's strongest feature, short-lived database users, belongs to `Postgres` here. **Cost:** we write security-critical code, so an outside review before production is a requirement. Anyone who runs Vault or OpenBao uses it through `source.external`.

## 6. How it works on our own nodes

### The keeper
A small separate process beside each store member (in `dev` it runs inside the core). Only the keeper ever holds keys or plain values. The core, the replicated log, streams and backups see ciphertext.

| Key | Protects | Kept |
|---|---|---|
| Root key | namespace keys | in the keeper's memory only: locked, excluded from dumps |
| Namespace key | version keys | in the store, encrypted |
| Version key | one version of one secret | in the store, encrypted |
| Node key | deliveries to one node | sealed by that node's TPM |

Each ciphertext is bound to installation, namespace, secret and version IDs, so it cannot be moved to another object. IDs and not paths, so moving a namespace re-encrypts nothing. Changing the root key re-encrypts only the namespace keys. AES-256-GCM for values, HPKE (RFC 9180) with P-256 for deliveries, so that the node key can later stay inside the TPM.

### Delivery
1. The scheduler places a copy. The node asks for exactly the versions that copy uses.
2. The keeper reads the placement and `access` from committed state itself, writes the delivery to the audit log, and encrypts the value for that node's key.
3. The node keeps this envelope on disk and decrypts it into memory-only files when the copy starts. Variables never reach an on-disk container configuration.
4. When the copy is gone, the envelope is deleted.

| Situation, with the store down or locked | Result |
|---|---|
| Running copy | unaffected, without time limit |
| Copy restarts, agent restarts, or node reboots | starts from the local envelope. A kubelet keeps secrets in memory only (`pkg/kubelet/secret/secret_manager.go`), so it needs the API server after a reboot |
| New copy on another node | **waits.** Sending values to nodes "just in case" would widen what one stolen node reveals |

**What a compromised node can read:** everything delivered to copies on it, now and earlier if its envelopes were copied. It cannot ask for more. Root on a store member, or a fully compromised core that places a fake copy on its own node, can get any value. The keeper stops leaks through logs, dumps, disks and backups, not an attacker who owns the core.

### What unlocks the first key
Set per installation. Every mode also has recovery shares.

| `unlock` | After a full power loss | Protects against | Not against |
|---|---|---|---|
| `members`, default | nobody needed. Each member's TPM releases one share; a majority rebuilds the root key | stolen disks, a stolen member | theft of the whole rack, root on a running member |
| `people` | 3 of 5 people enter shares | also the whole rack | a long outage at night |
| `hsm` | a network HSM over PKCS#11 | also key extraction | losing the HSM |
| `cloudKms` | the cloud's key service | – | an outage or deletion there |
| `file` | nobody | nothing | `dev` only |

`members` costs no availability, because the store needs the same majority to work at all. Oxide uses this design for its racks ([RFD 238](https://rfd.shared.oxide.computer/rfd/0238)). Removing a member makes a new root key and new shares.

The TPM seal is tied to the signer of the boot software, not to exact firmware measurements, so updates do not lock members out. A member whose TPM refuses gets a new share from the others after a person approves it.

**There is no circle at start-up:**
1. Each node's TPM releases its node key. All copies it had before start again, with no store, Git or registry.
2. Store members start from binaries on the host. Their own network keys sit in their TPMs, not in the store.
3. A majority rebuilds the root key. New copies and rotations work again.

**The recovery kit** is made at bootstrap: 5 shares of which any 3 rebuild the root key, the backup location with its credential, and the installation's fingerprint. It must be kept outside kermanich. Bootstrap finishes only after the shares have been typed back once. **Cost:** three people together can decrypt a stolen backup.

### Rotation
Two values are valid at the same time, or it is an outage.

| Step | `Postgres` password | Third party with an API | Third party without |
|---|---|---|---|
| 1. Create | the `Postgres` controller sets the password of the second of two login roles | an `issuer` hook creates a second key | a person creates it and runs `secret set` |
| 2. Test | log in with it | one harmless call | optional check |
| 3. Deliver | staged rollout of all readers | same | same |
| 4. Confirm | no session uses the old role | the issuer shows no use of the old key | all copies run the new version **and** a person confirms |
| 5. Revoke | lock the old role | disable, wait `overlap`, delete | a person does it; the operation stays open until then |

Each step is stored and can be resumed. Stopping before step 5 leaves both values valid. "Delivered" alone never leads to a revocation.

**Going back.** Rolling back a program keeps the *current* secret version, because the old one may be revoked. Only a rollout caused by the secret itself goes back to the older version, and step 5 waits until its watch period has ended.

### Values from a store outside
The keeper reads the version number every 5 minutes, fetches only new versions, and keeps an encrypted copy of versions in use. A missing value or an error means "hold". The credential for the store comes from `Identity` and is bound to one namespace. `keepCopy: false` exists for companies that forbid the copy; then new copies wait whenever that store is down, and the plan says so.

### Helm
Values that a chart generates go to the keeper during import, under a stable ID of release, object and key, and later imports reuse them. They default to `onLoss: dataLost`, because some encrypt data: without Airflow's Fernet key its stored credentials are unreadable ([docs](https://airflow.apache.org/docs/apache-airflow/stable/security/secrets/fernet.html)). Published defaults are refused on a new install: the Harbor chart 1.20.0 ships the encryption key `not-a-secure-key`.

## 7. Operations

| Day | Operation | Effect | Can lose |
|---|---|---|---|
| 1 | `set` | new version, then rollouts | nothing |
| 1 | adopt from Kubernetes, a chart or a cloud store | creates | nothing; the source is left alone |
| 2 | `rotate` | acts, with the five steps | nothing |
| 2 | `revoke-now` | acts: skips confirm and overlap | availability of copies on the old value, not data |
| 2 | `who-can-read`: workloads, nodes, people | reads | – |
| 2 | `who-read`: deliveries and people, with time | reads | – |
| 2 | `exposed --by Node/n7`, or a person or workload | lists all values it ever received; can start a rotation for the whole list | – |
| 2 | `reveal` | opens a session. Own permission, needs a reason, marks the version as seen | – |
| 2 | `delete`, `restore` a version | status. Refused while in use | nothing for 30 days |
| 2 | recovery drill: people enter shares, the keeper only checks them | acts | nothing |
| 2 | change the root key, replace recovery shares | acts | nothing |
| 3 | `destroy` a version | permanent | **data, needs a signature** unless `onLoss: reissue` |
| 3 | restore the store onto empty hardware | from backup plus 3 recovery shares | writes since the backup |
| 3 | retire an installation's root key | permanent | **every value, needs a signature** |

- With `onLoss: reissue`, a deleted version is destroyed after `keepDeleted`. With `dataLost` it stays until a signed `destroy`.
- Revoking happens at the issuer. Removing envelopes from nodes is only clean-up, because a node may be offline.
- A destroyed value still exists in older backups until they expire.
- `who-read` proves that a value reached a copy. It cannot prove that the program opened the file.
- Rotating an encryption key adds a version and keeps the old one for decryption.

## 8. Swapping the class

**Live.** The value is copied to the new store, read back and compared inside the keeper. The version number stays, so nothing rolls out. The old place is deleted after 30 days. Google fixes replica locations at creation and Azure fixes the retention period, so changing those makes a new object behind the same name.

## 9. When things fail

| What fails | Result |
|---|---|
| Store, Git, control plane, cloud store | section 6: copies run, restart and reboot. New copies wait on other nodes |
| One member of three | no effect |
| All members restart | unlock by majority. The store is readable but "locked" until then; plans work |
| Root key and recovery shares lost | **every value is lost.** Running copies continue. `reissue` values are generated again, imported ones must be typed again, `dataLost` ones are gone. Alarm when the last drill is older than a year |
| A value vanished but is declared | stop and ask. Never generate a new one by itself |
| Rotation stops halfway | both values stay valid, alarm after `overlap` |
| Issuer cannot be reached | no revocation |
| Node without a TPM | node key in a file. A stolen disk reveals its envelopes; `doctor` lists such nodes |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Vault lost its leader in December 2025. Services needed it all the time, restarted in loops, and overloaded the database: about 90 minutes | [SecureAuth](https://status.secureauth.com/incidents/hyklwdf7sw57) | No API for programs. A restart never needs the store |
| Vault served an expired certificate that had already been renewed. The wrapper that renewed leases ended healthy programs: 22 minutes, October 2020 | [GoCardless](https://gocardless.com/blog/incident-review-service-outage-on-25-october-2020/) | The agent can never stop a program over a secret. No leases. The store's own keys do not come from a certificate service |
| Rotated credentials went to the wrong environment, then the old ones were deleted: all R2 writes failed for 67 minutes, March 2025 | [Cloudflare](https://blog.cloudflare.com/cloudflare-incident-march-21-2025/) | Step 4. Evidence comes from the issuer, not from the deploy tool |
| 4 leaked credentials out of thousands were not rotated because people believed they were unused. Attackers got in. Over 5,000 were rotated afterwards | [Cloudflare](https://blog.cloudflare.com/thanksgiving-2023-security-incident/) | `exposed --by`, built from delivery records |
| Encrypted customer secrets were exposed because the keys were taken from a running process. All customers were told to rotate, January 2023 | [CircleCI](https://circleci.com/blog/jan-4-2023-incident-report/) | Keys live in a separate process. Rotation of a whole list is one operation. Section 6 says what this does not protect |
| Of leaked credentials that were valid in 2022, over 64% still worked in January 2026 | [GitGuardian](https://blog.gitguardian.com/the-state-of-secrets-sprawl-2026/) | A rotation is finished at step 5, not step 3, and stays visibly open |
| A changed script sent the environment variables of CI jobs to an attacker for two months, 2021 | [Codecov](https://about.codecov.io/security-update/) | Files are the default |
| External Secrets stopped releases in August 2025 because its maintainers were exhausted. In 2026 a template function read other namespaces with the controller's rights. It is active again: 3.0.0 in December 2026 | [The Stack](https://www.thestack.technology/crisis-wracked-eso-finds-cncf-home-lots-of-volunteers/), [advisory](https://github.com/external-secrets/external-secrets/security/advisories/GHSA-77v3-r3jw-j2v2) | Part of the core, not an add-on. Store credentials are bound to one namespace. `compose` cannot look anything up |
| With a few hundred objects, new secrets took 4 to 7 minutes to appear. AWS charges $0.05 per 10,000 calls, so 5,000 secrets polled every minute cost about $1,080 a month (our calculation) | [issue 2837](https://github.com/external-secrets/external-secrets/issues/2837), [prices](https://aws.amazon.com/secrets-manager/pricing/) | Poll version numbers every 5 minutes, fetch on change, deliver by placement |
| An Azure Storage failure on 2026-12-13 also hit Key Vault | [Azure](https://azure.status.microsoft/en-us/status/history/) | Cloud classes use the same local envelopes and encrypted copy |
| A deleted KMS key leaves "no way to recover the cluster" on EKS. OpenBao's recovery keys cannot decrypt, so losing the seal loses everything, backups included | [EKS](https://docs.aws.amazon.com/eks/latest/userguide/enable-kms.html), [OpenBao](https://openbao.org/docs/concepts/seal/) | Our recovery shares rebuild the root key itself, in every mode |
| The April 2026 Windows update sent some PCs into BitLocker recovery, reportedly because of boot measurements | second-hand: [Windows Central](https://www.windowscentral.com/microsoft/windows-11/windows-11-april-2026-update-breaks-bitlocker-for-some-pcs-heres-the-fix) | TPM seal bound to the signer. A member can always rejoin through the others |
| Oxide found datasets that should have been encrypted and were not. They held the keys for other data | [advisory](https://docs.oxide.computer/security/advisories/20240118-1) | A known marker value is stored at bootstrap. If it is ever found readable in the log, a backup or on disk, the store stops and raises an alarm |
| The Secrets Store CSI driver wrote access tokens to its log | [CVE-2023-2878](https://groups.google.com/g/kubernetes-security-announce/c/5K8ghQHBDdQ) | Secret values have their own type in our code that cannot be printed |
| Clouds make deletion slow on purpose, but Terraform's Azure provider purges deleted secrets by default, which skips the recovery period | `internal/features/defaults.go:33`, commit `0c50f4d4a0b4` | 30 days everywhere. The deletion gate treats a purge or a forced delete as its own signed call |

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| `kubernetes` `1218fe6f2048`: `plugin/pkg/auth/authorizer/node/node_authorizer.go` | a node may only get secrets of copies placed on it | per version, checked again in the keeper |
| same: `pkg/volume/secret/secret.go` | memory-only files, written atomically | `optional` is gone: a missing secret always waits and says so |
| same: `staging/src/k8s.io/apiserver/pkg/server/options/encryptionconfig/config.go` | – | there, an unmatched type falls back to plain text. Here no such mode exists |
| `enhancements` `c8f520d67403`: KEP-3299 (KMS v2) | key hierarchy, no outside call per object, key ID stored with the data | KMS v2 excludes recovery after a lost key; we require it |
| same: KEP-1412 (immutable secrets) | versions never change | always, not by choice |
| [Docker Swarm secrets](https://docs.docker.com/engine/swarm/secrets/) | encrypted in the Raft log, sent only to nodes with a task, usable while disconnected | versions built in, envelopes kept on the node's disk |
| [RFD 238](https://rfd.shared.oxide.computer/rfd/0238) | majority unlock | standard TPMs instead of an own root of trust |
| [AWS rotation strategies](https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotation-strategy.html) | two alternating users | confirmation before the old one ends |
| `tf-aws` `2e4ba701d503`: `internal/service/secretsmanager/secret.go` | 30-day recovery default | `0` there deletes at once; here that needs a signature |

## 12. Hardest problems and cost

1. **Writing key handling ourselves.** About 6,000–10,000 lines of Rust *(estimate)*. Needs an outside review. The Rust HPKE crate we looked at names no paid audit, so this choice needs checking too.
2. **TPMs in practice.** Firmware differs, and clearing one is easy. Rejoining has to be routine, and the simulator must cover members that fail to unlock.
3. **Proving that an old value is unused.** Many vendors show nothing. A person then decides, with delivery records as help.
4. **Issuer hooks** are one piece of work per vendor. Start with none except AWS access keys, where `Identity` is the better answer anyway.
5. **Recovery shares get lost** over years. Only the yearly drill helps.

## 13. Needs from others

- **`Pod`:** `at` and `as` on `uses` for secrets; no variables in on-disk configuration; which copies run which secret version; the same start rule after a reboot.
- **`Service` and other workloads:** rolling back must exclude secret versions (question 1).
- **`Config`:** accept a `Secret` reference only for whole files; `compose` covers mixed files.
- **`Postgres`:** two login roles per user and "who is connected" for step 4. Prefer certificates from `Identity`.
- **`Identity`:** node identity with a TPM-held key, and credentials for outside stores.
- **`Registry`:** images already on a node must be usable after a reboot.
- **Core:** a delivery record per node and version in the audit log, purges in the deletion gate, and store backups that can be restored with the recovery kit alone.

## 14. Open questions

1. **The README says a new secret version rolls like a program version.** True forwards, wrong backwards: going back would bring a revoked credential. Recommended: change the README to "a rollback keeps current secret versions".
2. **The keeper is not really part of `Secret`.** `Postgres`, `Domain`, `Identity` and `Registry` need it too. Recommended: make it a part of the core in IDEA.md section 13, and keep `Secret` as the thin resource on top. `Secret` and `Config` stay separate, because their permissions and plans differ.
3. **Default unlock: `members` or `people`?** Recommended: `members`, because waiting for three people makes every power cut longer. Sites without locked rooms choose `people`.
4. **Do we need the cloud classes at first?** The self-hosted store works in clouds with `cloudKms`, and `source.external` reads existing cloud secrets. Only other cloud services that read a secret directly need the cloud classes. Recommended: build `standard` and `external` first.
5. **Keep an encrypted copy of outside values?** Recommended: yes by default. Without it, someone else's outage stops our new copies.
