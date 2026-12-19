# Secret

Status: design, 2026-12-19. OpenBao itself was tested on a laptop; section 6 says what and with which result. Nothing of ours is built. Numbers marked *(estimate)* are ours.

## 1. What it is

A `Secret` is a named set of values that must not be readable in Git, a plan or a log. Git holds the rule for getting the value and the list of who may use it. The value lives in OpenBao, which runs beside the core, or in a cloud's store.

**Use fewer of them.** `Identity` gives a workload a short-lived credential that needs no rotation and no storage. A `Secret` is for what cannot do that: third-party keys, programs that only take a password, encryption keys of applications. When a value looks like a cloud access key, the plan suggests `Identity`.

**It is not:**
- for credentials of data resources. `Postgres` owns its passwords and uses the same machinery (section 6), without a `Secret` object.
- for certificates. `Domain` owns those.
- a service that programs call. There is no "get secret" API for workloads. **Containers never call OpenBao and never hold a token for it.**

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

No value, length, hash or "same as before". A hash of a short password can be guessed offline, and a pull request keeps it forever. The courier (section 6) can compare two values for someone who may read both.

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `class`, `requires` | see README | namespace | live, section 8 |
| `source.generate` | `bytes`, `password` with length and characters, or `keypair` | | applies from the next rotation. It never replaces an existing value |
| `source.import` | key names a person fills in | | a new key waits for its value |
| `source.external` | store, path and optional version in AWS, Google, Azure, or a Vault or OpenBao that you already run (KV v2 API) | | new version, rollout |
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
| Value lives in | OpenBao, 1 copy | OpenBao, 3 copies | Secrets Manager | Secret Manager | Key Vault |
| What unlocks it | key file on the same disk | the same key, sealed by each machine's TPM | KMS | Google-managed or Cloud KMS | Key Vault |
| `survives` | process, reboot | machine; zone with members in 3 zones | zone; region with replicas | region (automatic replication) | zone; region read-only, after hours |
| `maxDataLoss` | 0 for a crash | 0 for one machine | not stated by AWS | not stated | 0 for a zone, some for a region |
| Downtime of running copies | 0 | 0 | 0 | 0 | 0 |
| Deleted version recoverable | 30 days | 30 days | 7–30 days | only with delayed destroy switched on | 7–90 days |
| Memory per machine | OpenBao about 100 MiB measured, 512 MiB reserved; courier 20 MiB *(estimate)* | same | 0 | 0 | 0 |

Sources: [AWS quotas](https://docs.aws.amazon.com/secretsmanager/latest/userguide/reference_limits.html) and [deletion](https://docs.aws.amazon.com/secretsmanager/latest/userguide/manage_delete-secret.html), [Google replication](https://docs.cloud.google.com/secret-manager/docs/choosing-replication) and [destroy](https://docs.cloud.google.com/secret-manager/docs/destroy-secret-version), [Azure reliability](https://learn.microsoft.com/en-us/azure/reliability/reliability-key-vault) and [soft delete](https://learn.microsoft.com/en-us/azure/key-vault/general/soft-delete-overview). The AWS zone promise is our reading of a regional service; its resilience page gives no number.

Delivery is the same in every class, so a program cannot tell them apart. `standard` also works on cloud machines; only the holder of the unlock key differs (section 6).

### What OpenBao costs us
**OpenBao 2.7.4** (2026-12-17, MPL-2.0) runs unmodified, as its own program. We do not write storage encryption, replication or certificate signing. In return we take on a second Raft cluster, a second backup, a second audit log, and one more thing to unlock after a power loss. It is Go, not Rust. We use about a tenth of it and must patch all of it: its changelog lists 46 security advisories for 2026, four of them for access across namespaces, and only the newest minor version gets fixes for long ([changelog](https://github.com/openbao/openbao/blob/v2.7.4/CHANGELOG.md), [dates](https://endoflife.date/openbao)). Upgrading within days must be routine. It also cannot unlock by a majority of machines, so one stolen machine is worth more than in our first design (section 6).

## 6. How it works on our own nodes

### Two processes beside the core

| | OpenBao | The **courier** |
|---|---|---|
| Is | the unmodified program, one per core member (one in `dev`) | a small Rust process of ours, one per core member, separate from the core also in `dev` |
| Does | stores values, signs certificates and tokens | checks placement and `access`, fetches from OpenBao, encrypts for one node |
| Keeps | everything, encrypted | no values and no data keys. A copy of the placement table on disk, and a login key in the TPM |
| Reached by | its own courier, over a Unix socket. Other members, over TLS, for replication only | node agents, the core, the renewer of `Domain` |

Both are system services from the host's disk, never copies in the cluster, because the core needs them to start. The courier is separate from the core so that no plain value enters the core's memory, log or dumps, and so that it works while the core is down.

**The courier is the only client.** OpenBao does not know about workloads. It cannot check that the right copy asks, so a bug in the courier is a leak. This is the part that most needs an outside review.

### Layout in OpenBao

| Path | Engine | Holds |
|---|---|---|
| `secrets/` | KV v2 | `secrets/data/<namespace ID>/<secret ID>/<version>` |
| `identity-ca/` | PKI | workload certificates, see [`identity.md`](identity.md) |
| `hosts-ca/` | PKI | internal host names for [`Domain`](domain.md) |
| `signing/` | transit | `workload-token` and `engine-token`, the keys for JWTs |
| `intake/` | transit | the key that a value is encrypted for on its way in. It never leaves OpenBao |
| `auth/hosts/` | JWT login | public keys of the couriers |

- **One path per version, not OpenBao's own versions.** KV v2 keeps [10 versions by default](https://openbao.org/docs/internals/limits/) and silently drops older ones, which would lose an encryption key. With `max_versions=1`, `cas_required=true` and a policy that allows `create` but not `update`, a version can be written once and never changed. One version may be up to about 1 MiB, so our 64 KiB fit.
- **IDs and not paths,** so moving a namespace moves nothing.
- **No OpenBao namespaces.** They separate administrators, and we have one client. They were also the source of several of this year's security fixes.
- **Policies:** `courier` may create and read values and sign. `destroy` may delete, with a token that lives one minute and is used only after the courier has checked the signature itself. `upkeep` may change mounts, upgrade and take snapshots, and has no right to values. Whoever can change policies can still give himself that right, so `upkeep` is used only by the installer on the host.
- **People have no account.** They use `kermanich secret …`. The root token is revoked at the end of bootstrap; three holders of recovery shares can make a new one.
- **Login:** the courier signs a one-minute JWT with a key in its TPM, and OpenBao knows only the public key ([JWT login](https://openbao.org/docs/auth/jwt/)). Nothing there expires. It gets a *batch* token: [not stored, not renewable](https://openbao.org/docs/concepts/tokens/). The token lives 24 hours and is replaced every hour. If OpenBao is down for longer, the courier just logs in again afterwards. There are no leases, so nothing is revoked by a long outage.
- **The TLS certificate between members** is made at bootstrap, valid for ten years and pinned. It does not come from OpenBao, or an expired one could lock us out.
- **Audit:** [if no audit device can write, OpenBao answers nothing](https://openbao.org/docs/audit/), and a device that blocks makes it hang. So two files on two file systems, rotated by size, and never a network target. `Telemetry` reads the files. Values appear only as keyed hashes. One operation writes about 3.6 KB (measured): roughly 19 GB a day at 100,000 copies, 1 GB compressed *(estimate)*.

### Delivery
1. The scheduler places a copy. The node asks a courier for exactly the versions that copy uses.
2. The courier reads the placement and `access` from committed state itself, writes the delivery to the audit log, fetches the value, and encrypts it for that node's key (HPKE, RFC 9180, with P-256, so that the node key can stay in the TPM). The envelope is bound to installation, secret, version and node IDs.
3. The node keeps this envelope on disk and decrypts it into memory-only files when the copy starts. Variables never reach an on-disk container configuration.
4. When the copy is gone, the envelope is deleted.

| Situation, with OpenBao or the courier down or locked | Result |
|---|---|
| Running copy | unaffected, without time limit |
| Copy restarts, agent restarts, or node reboots | starts from the local envelope. A kubelet keeps secrets in memory only (`pkg/kubelet/secret/secret_manager.go`), so it needs the API server after a reboot |
| New copy on another node | **waits.** Sending values to nodes "just in case" would widen what one stolen node reveals |

**"Not found" needs care.** Standbys answer reads, but a little late: right after a write, the standby we wrote through said "not found" in all of 300 tries, for up to 0.1 seconds. The courier sends [the index of its last write](https://openbao.org/docs/concepts/consistency/), and believes "not found" only from the active member.

**What a compromised node can read:** everything delivered to copies on it, now and earlier if its envelopes were copied. It cannot ask for more. Root on a core member, or a fully compromised core that places a fake copy on its own node, can get any value. This design stops leaks through logs, dumps, disks and backups, not an attacker who owns the core.

### What unlocks OpenBao
OpenBao encrypts its data with a key that is itself encrypted by a *seal*. Every member needs the same seal to start and to join.

| [Seal](https://openbao.org/docs/configuration/seal/) | Without a cloud? | For us |
|---|---|---|
| Shamir, the default | yes | people must unlock **each** member after every restart |
| **`static`**: a 32-byte key from a file | yes | **our choice everywhere** |
| `transit` | needs a second OpenBao, which needs unlocking too | no |
| `kmip`, `pkcs11` (plugin) | needs a network HSM | later, for those who own one |
| `awskms`, `gcpckms`, `azurekeyvault` and others (plugins since 2.7) | no | no: the key cannot be put into a recovery kit |

- **There is no TPM seal.** A TPM behind `pkcs11` does not fit three members either, because each chip has its own key and all members share one seal.
- **Only one seal at a time.** Several in parallel, and an [emergency seal](https://openbao.org/community/rfcs/emergency-seal/) for people, are proposals without code in 2.7.4.
- **If the seal key is lost, everything is lost, snapshots included.** The "recovery keys" that OpenBao hands out [only authorise; they cannot decrypt](https://openbao.org/docs/concepts/seal/).

So we use the one seal whose key we can hold, and vary only who hands it over at start. OpenBao's documentation recommends `static` only where another source of trust protects the key. Here that is:

| `unlock` | The key comes from | After a full power loss | Does not protect against |
|---|---|---|---|
| `file`, `dev` only | a file on the same disk | nobody needed | anything |
| **`tpm`, default without a cloud** | a file sealed by that machine's TPM. systemd opens it into memory for OpenBao alone ([`systemd-creds`](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html)) | nobody needed | **theft of one whole machine**, root on a running member |
| **`cloudKms`, default in a cloud** | a file encrypted by the cloud's key service, opened at start with the machine's role | nobody needed | an outage there |
| `people` | 3 of 5 people enter shares, once per machine | people needed | a long outage at night |

**What got weaker.** Our first design needed a majority of machines to rebuild the key. Now each machine can open its own copy. A stolen disk is still useless, and so is a disk in another machine. But a whole stolen machine starts and unlocks itself, and the thief then needs only root on it. Firmware TPMs in some AMD processors [have been opened with physical access](https://arxiv.org/abs/2304.14717). Where machines can be carried away, use `people`. After a theft, change the key and rotate the values.

The TPM releases the key only for the same Secure Boot state. Firmware updates can change that. A member whose TPM refuses gets the key again from a healthy member, after a person approves it. Binding to signed system images instead is better, and needs our own images first.

**There is no circle at start-up:**
1. Each node's TPM releases its node key. All copies it had before start again, with no OpenBao, core, Git or registry.
2. OpenBao and the core start from the host's disk. Neither needs a certificate from the other.
3. Two of three OpenBao members find each other. New copies, certificates and rotations work again.

### The recovery kit and the drill
Made at bootstrap, for five people. Each gets a card with two strings: a share of the seal key (we split it) and one of OpenBao's recovery shares. Any three suffice. With it go the backup locations with their credentials and the installation's fingerprint. It is kept outside kermanich, and bootstrap finishes only after the shares have been typed back once. **Cost:** three people together can decrypt a stolen backup.

**The seal key must be in the kit, or the TPMs are the only copy.** Three broken mainboards would then destroy every value.

Yearly drill, and after every key change, on a spare machine without network access to anything real:
1. Three people rebuild the seal key in memory. Start an empty OpenBao with it, the same version or newer.
2. Restore the last snapshot. It opens only with the right key.
3. Use the recovery shares to make a root token. The endpoint for this is [off by default](https://openbao.org/docs/api/system/generate-root/) and is opened for this step only. Register the new machines' courier keys and revoke the token.
4. Read the marker value, compare the list of versions with the core's, wipe the machine.

### Three copies, backup and upgrade
- **Joining:** members find each other from a fixed list. A new one must prove that it has the seal key. It votes after 10 healthy seconds ([autopilot](https://openbao.org/docs/concepts/integrated-storage/autopilot/)). Removing dead members automatically stays off; `node retire` does it.
- **Without a majority** nothing can be written and nobody can log in, but **a single survivor keeps reading and signing** for as long as its courier's token lives, up to 24 hours.
- **Backup:** a snapshot every hour and after every write of a value *(estimate: at most one a minute)*, to the backup `Bucket` and one other place. Take the core's backup first and OpenBao's second. Versions never change, so the later snapshot contains everything the earlier core backup names. A name without a value is "hold", never "create".
- **Upgrade:** snapshot, then the standbys one by one, the active member last. [There is no way back](https://openbao.org/docs/guides/upgrade/) except restoring the snapshot, and an older version must never take over from a newer one.

### What was tested
OpenBao 2.7.4, official container, arm64, Docker on a Mac, 2026-12-19, throwaway data.

| Test | Result |
|---|---|
| Three members, `static` seal, automatic join over TLS | worked; all three voted within 25 s |
| Kill the active member | reads, certificates and tokens on the other two went on without one error. Writes and logins stopped for about 10 s |
| Kill two of three | the last one read and signed for the 80 s of the test, also after its own restart with an existing token. Writes and logins failed |
| Kill all three, start them | unlocked by themselves at once, reading and signing with an existing token immediately. Writes and logins after 19 s |
| Snapshot of 14,000 values into an empty cluster with the same seal key | complete, also after a restart. Old login keys and shares were valid, the new ones gone |
| Same with another seal key | refused. Forced: OpenBao stayed locked |
| New root token from 3 of 5 recovery shares | worked after enabling the endpoint |
| Change the seal key | worked with one restart on a single member |
| Audit disk full | every request failed until there was room |
| Key sealed with `systemd-creds` and a software TPM | came back equal; a second TPM could not open it |
| Courier login with a signed JWT (key in a file), batch token | worked |
| Write a version twice | refused |
| 64 KiB value | worked |

**Memory:** 30–45 MiB of its own when idle and about 60 MiB under load (sampled), plus the mapped database file: about 100 MiB resident with 14,000 values. The highest seen was 225 MiB, after a restart and a snapshot. **CPU:** about 1% of a core when idle. One member made about 480 writes a second (16 at a time), 5,600 reads, 3,600 certificates or 2,700 RSA tokens, with the load generator on the same machine.

**Not tested:** a real TPM and the hand-over by systemd at boot, x86 machines, real networks and disks, an upgrade, replacing a member, network splits, `cloudKms`, `people`, `intake/`, the `destroy` and `upkeep` roles, two audit files, runs of more than a few minutes.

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
The courier reads the version number every 5 minutes, fetches only new versions, and keeps a copy of versions in use in OpenBao. A missing value or an error means "hold". The credential for the store comes from `Identity` and is bound to one namespace. `keepCopy: false` exists for companies that forbid the copy; then new copies wait whenever that store is down, and the plan says so.

### Helm
Values that a chart generates go to the courier during import, under a stable ID of release, object and key, and later imports reuse them. They default to `onLoss: dataLost`, because some encrypt data: without Airflow's Fernet key its stored credentials are unreadable ([docs](https://airflow.apache.org/docs/apache-airflow/stable/security/secrets/fernet.html)). Published defaults are refused on a new install: the Harbor chart 1.20.0 ships the encryption key `not-a-secure-key`.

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
| 2 | recovery drill, section 6 | acts, on a spare machine | nothing |
| 2 | change the seal key, replace the shares. Each member restarts once | acts | nothing. **Older snapshots still need the old key,** so its cards are kept until they expire |
| 2 | upgrade OpenBao | acts | nothing; a step back loses writes since the snapshot |
| 3 | `destroy` a version | permanent | **data, needs a signature** unless `onLoss: reissue` |
| 3 | restore the store onto empty hardware | from a snapshot plus 3 people with their cards | writes since the backup |
| 3 | retire an installation's seal key | permanent | **every value, needs a signature** |

- With `onLoss: reissue`, a deleted version is destroyed after `keepDeleted`. With `dataLost` it stays until a signed `destroy`.
- Revoking happens at the issuer. Removing envelopes from nodes is only clean-up, because a node may be offline.
- A destroyed value still exists in older backups until they expire.
- `who-read` proves that a value reached a copy. It cannot prove that the program opened the file.
- Rotating an encryption key adds a version and keeps the old one for decryption.

## 8. Swapping the class

**Live.** The value is copied to the new store, read back and compared inside the courier. The version number stays, so nothing rolls out. The old place is deleted after 30 days. Google fixes replica locations at creation and Azure fixes the retention period, so changing those makes a new object behind the same name.

## 9. When things fail

| What fails | Result |
|---|---|
| OpenBao, courier, Git, control plane, cloud store | section 6: copies run, restart and reboot. New copies wait on other nodes |
| One member of three | no effect on delivery. Writes pause about 10 seconds if it was the active one |
| Two members of three | the last one delivers and signs for up to 24 hours. Nothing new can be stored |
| All members restart | each unlocks itself. New deliveries need two of three, because couriers must log in again. Plans work |
| Audit files cannot be written | OpenBao refuses everything. Alarm at 70% full |
| Seal key lost on all machines, and the cards too | **every value is lost.** Running copies continue. `reissue` values are generated again, imported ones must be typed again, `dataLost` ones are gone. Alarm when the last drill is older than a year |
| A value vanished but is declared | stop and ask. Never generate a new one by itself |
| Rotation stops halfway | both values stay valid, alarm after `overlap` |
| Issuer cannot be reached | no revocation |
| Node without a TPM | node key in a file. A stolen disk reveals its envelopes; `doctor` lists such nodes |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| Vault lost its leader in December 2025. Services needed it all the time, restarted in loops, and overloaded the database: about 90 minutes | [SecureAuth](https://status.secureauth.com/incidents/hyklwdf7sw57) | No API for programs. A restart never needs the store |
| Vault served an expired certificate that had already been renewed. The wrapper that renewed leases ended healthy programs: 22 minutes, October 2020 | [GoCardless](https://gocardless.com/blog/incident-review-service-outage-on-25-october-2020/) | The agent can never stop a program over a secret. No leases. OpenBao's own TLS certificate does not come from OpenBao |
| Rotated credentials went to the wrong environment, then the old ones were deleted: all R2 writes failed for 67 minutes, March 2025 | [Cloudflare](https://blog.cloudflare.com/cloudflare-incident-march-21-2025/) | Step 4. Evidence comes from the issuer, not from the deploy tool |
| 4 leaked credentials out of thousands were not rotated because people believed they were unused. Attackers got in. Over 5,000 were rotated afterwards | [Cloudflare](https://blog.cloudflare.com/thanksgiving-2023-security-incident/) | `exposed --by`, built from delivery records |
| Encrypted customer secrets were exposed because the keys were taken from a running process. All customers were told to rotate, January 2023 | [CircleCI](https://circleci.com/blog/jan-4-2023-incident-report/) | Keys live in OpenBao, outside the core. Rotation of a whole list is one operation. Section 6 says what this does not protect |
| Of leaked credentials that were valid in 2022, over 64% still worked in January 2026 | [GitGuardian](https://blog.gitguardian.com/the-state-of-secrets-sprawl-2026/) | A rotation is finished at step 5, not step 3, and stays visibly open |
| A changed script sent the environment variables of CI jobs to an attacker for two months, 2021 | [Codecov](https://about.codecov.io/security-update/) | Files are the default |
| External Secrets stopped releases in August 2025 because its maintainers were exhausted. In 2026 a template function read other namespaces with the controller's rights. It is active again: 3.0.0 in December 2026 | [The Stack](https://www.thestack.technology/crisis-wracked-eso-finds-cncf-home-lots-of-volunteers/), [advisory](https://github.com/external-secrets/external-secrets/security/advisories/GHSA-77v3-r3jw-j2v2) | Part of the core, not an add-on. Store credentials are bound to one namespace. `compose` cannot look anything up |
| With a few hundred objects, new secrets took 4 to 7 minutes to appear. AWS charges $0.05 per 10,000 calls, so 5,000 secrets polled every minute cost about $1,080 a month (our calculation) | [issue 2837](https://github.com/external-secrets/external-secrets/issues/2837), [prices](https://aws.amazon.com/secrets-manager/pricing/) | Poll version numbers every 5 minutes, fetch on change, deliver by placement |
| An Azure Storage failure on 2026-12-13 also hit Key Vault | [Azure](https://azure.status.microsoft/en-us/status/history/) | Cloud classes use the same local envelopes and encrypted copy |
| A deleted KMS key leaves "no way to recover the cluster" on EKS. OpenBao's recovery keys cannot decrypt, so losing the seal loses everything, backups included | [EKS](https://docs.aws.amazon.com/eks/latest/userguide/enable-kms.html), [OpenBao](https://openbao.org/docs/concepts/seal/) | We hold the seal key ourselves and its shares are in the kit, in every mode. No cloud seal |
| The April 2026 Windows update sent some PCs into BitLocker recovery, reportedly because of boot measurements | second-hand: [Windows Central](https://www.windowscentral.com/microsoft/windows-11/windows-11-april-2026-update-breaks-bitlocker-for-some-pcs-heres-the-fix) | A member whose TPM refuses gets the key from the others |
| Oxide found datasets that should have been encrypted and were not. They held the keys for other data | [advisory](https://docs.oxide.computer/security/advisories/20240118-1) | A known marker value is stored at bootstrap. If it is ever found readable in the core's log, a backup or on disk, an alarm is raised and deliveries stop |
| The Secrets Store CSI driver wrote access tokens to its log | [CVE-2023-2878](https://groups.google.com/g/kubernetes-security-announce/c/5K8ghQHBDdQ) | Secret values have their own type in our code that cannot be printed |
| Clouds make deletion slow on purpose, but Terraform's Azure provider purges deleted secrets by default, which skips the recovery period | `internal/features/defaults.go:33`, commit `0c50f4d4a0b4` | 30 days everywhere. The deletion gate treats a purge or a forced delete as its own signed call |

## 11. Prior art read

| Source | Take | Do differently |
|---|---|---|
| `kubernetes` `1218fe6f2048`: `plugin/pkg/auth/authorizer/node/node_authorizer.go` | a node may only get secrets of copies placed on it | per version, checked again in the courier |
| same: `pkg/volume/secret/secret.go` | memory-only files, written atomically | `optional` is gone: a missing secret always waits and says so |
| same: `staging/src/k8s.io/apiserver/pkg/server/options/encryptionconfig/config.go` | – | there, an unmatched type falls back to plain text. Here no such mode exists |
| `openbao` `d4c90227aed1` (v2.7.4): `website/content/docs/concepts/seal.mdx`, `configuration/seal/static.mdx`, `concepts/consistency.mdx`, `audit/index.mdx`, `internals/limits.mdx`, `CHANGELOG.md` | storage, seal, signing | one client, one path per version, seal key in our own kit |
| `enhancements` `c8f520d67403`: KEP-3299 (KMS v2) | key hierarchy, no outside call per object, key ID stored with the data | KMS v2 excludes recovery after a lost key; we require it |
| same: KEP-1412 (immutable secrets) | versions never change | always, not by choice |
| [Docker Swarm secrets](https://docs.docker.com/engine/swarm/secrets/) | encrypted in the Raft log, sent only to nodes with a task, usable while disconnected | versions built in, envelopes kept on the node's disk |
| [RFD 238](https://rfd.shared.oxide.computer/rfd/0238) | the model for unlocking by a majority of machines | not possible with OpenBao; each machine opens its own copy |
| [AWS rotation strategies](https://docs.aws.amazon.com/secretsmanager/latest/userguide/rotation-strategy.html) | two alternating users | confirmation before the old one ends |
| `tf-aws` `2e4ba701d503`: `internal/service/secretsmanager/secret.go` | 30-day recovery default | `0` there deletes at once; here that needs a signature |

## 12. Hardest problems and cost

1. **The courier decides who gets what.** About 3,000–5,000 lines of Rust *(estimate)*, instead of 6,000–10,000 for a store of our own. It still needs an outside review before it guards other people's data. The Rust HPKE crate we looked at names no paid audit, so this choice needs checking too.
2. **TPMs in practice.** Firmware differs, and clearing one is easy. Giving a member its key again has to be routine.
3. **Operating OpenBao unseen.** Users should never need to know it is there, so bootstrap, upgrade, restore and the drill must all be our commands. A fault in OpenBao is a fault in our product.
4. **Proving that an old value is unused.** Many vendors show nothing. A person then decides, with delivery records as help.
5. **Issuer hooks** are one piece of work per vendor. Start with none except AWS access keys, where `Identity` is the better answer anyway.
6. **Recovery shares get lost** over years. Only the yearly drill helps.

## 13. Needs from others

- **`Pod`:** `at` and `as` on `uses` for secrets; no variables in on-disk configuration; which copies run which secret version; the same start rule after a reboot.
- **`Service` and other workloads:** rolling back must exclude secret versions (question 1).
- **`Config`:** accept a `Secret` reference only for whole files; `compose` covers mixed files.
- **`Postgres`:** two login roles per user and "who is connected" for step 4. Prefer certificates from `Identity`.
- **`Identity`:** node identity with a TPM-held key, and credentials for outside stores.
- **`Registry`:** images already on a node must be usable after a reboot.
- **Core:** a delivery record per node and version in the audit log, purges in the deletion gate, and backups that can be restored with the recovery kit alone. The committed placement table as a stream for the courier. **Core members must recognise each other by node keys, not by certificates from OpenBao**, or a cold start is a circle.

## 14. Open questions

1. **The README says a new secret version rolls like a program version.** True forwards, wrong backwards: going back would bring a revoked credential. Recommended: change the README to "a rollback keeps current secret versions".
2. **The courier is not really part of `Secret`.** `Postgres`, `Domain`, `Identity` and `Registry` need it too. Recommended: make it a part of the core in IDEA.md section 13, and keep `Secret` as the thin resource on top. `Secret` and `Config` stay separate, because their permissions and plans differ.
3. **Default unlock: `tpm` or `people`?** Recommended: `tpm`, because waiting for three people makes every power cut longer. Sites without locked rooms choose `people`.
4. **Do we need the cloud classes at first?** OpenBao works on cloud machines with `cloudKms`, and `source.external` reads existing cloud secrets. Only other cloud services that read a secret directly need the cloud classes. Recommended: build `standard` and `external` first.
5. **Keep an encrypted copy of outside values?** Recommended: yes by default. Without it, someone else's outage stops our new copies.
6. **One OpenBao per cell, or one per installation?** Recommended: one per cell, like the store, so that a cell depends on no other. A value used in several cells is then copied between their couriers, which is not designed yet. The first build has one cell.
