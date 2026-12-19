# Domain

A DNS name, what it answers, and the certificate that proves it. Facts were checked on 2026-12-19 unless marked *(est.)*. Nothing here has been tested.

## 1. What it is

One `Domain` object is **one name**, such as `orders.example.com` or `*.apps.example.com`. It owns the records of that name and its certificate. The `Domain` at the top of a zone also says which DNS service holds the zone and who may use names in it.

**Position: name and certificate are one resource.** In Kubernetes they are two tools that do not know each other, and outages come from the gap: Bazel removed a DNS name, the certificate that listed it could not renew, and the site was down for 13 hours ([section 10](#10-what-operating-this-has-taught-others)). external-dns rejected a proposal to close it (`docs/proposal/009-acme-dns01-delegation-cname.md`, `b1adb1b`). The cases that seem to need two resources fit into one:

| Case | How |
|---|---|
| Certificate without control of DNS, such as a customer's own domain | `dns: external`. We validate over HTTP, and status lists the records the customer must create |
| Wildcard shared by teams | one `Domain` in the platform's namespace. Others use it by grant; the key stays in the proxies |
| Name without certificate (mail, TXT) | `certificate: none` |

It is not:
- **A registrar.** We check that the parent zone points to the right name servers, and when the registration ends.
- **Traffic control.** Shares belong to `Service`, paths to `Route`. DNS is not our failover mechanism.
- **Workload identity.** `Identity` says *who a program is*; a `Domain` certificate says *which name this is*. They use separate authorities, so one can never pass as the other.

## 2. Contract

- **DNS** over UDP and TCP: A, AAAA, CNAME, MX, TXT, SRV, CAA, NS.
- **ACME** (RFC 8555) with HTTP-01 and DNS-01, plus Renewal Information (RFC 9773), where the authority says when to renew.
- **X.509** with ECDSA P-256 keys. One name or one wildcard per certificate.
- **Signed zone transfer**, so that any DNS provider can be a secondary for a zone we host.

**Not yet: `dns-persist-01`**, where one lasting TXT record replaces a new record per renewal. The draft is [in last call at version 04](https://datatracker.ietf.org/doc/draft-ietf-acme-dns-persist/). Google supports [version 01](https://developers.google.com/public-key-infrastructure/updates/september2026-dns-persist-01), whose record version 04 calls malformed. Let's Encrypt was [waiting for draft changes](https://community.letsencrypt.org/t/dns-persist-01-deployment-status-and-timeline/246468) in June; I found no launch since. We add it when the RFC is out and two authorities support it. Its cost: whoever steals the ACME account key can get certificates.

## 3. Example

**A normal user writes no `Domain`.** A `Route` with `hosts: [orders.example.com]` creates one with defaults, and the plan shows it. The team only needs a grant from the platform team, which owns the zone:

```yaml
kind: Domain
name: example-com
spec:
  dnsName: example.com
  class: production
  zone: {authorities: [letsencrypt, zerossl]}    # also published as CAA records
  grants:
    - {namespace: /shop, names: [orders.example.com, "*.shop.example.com"]}
  records:
    - {type: MX, values: ["10 mail.example.net"]}
```

A customer's domain, which we do not control:

```yaml
kind: Domain
name: shop-of-customer
spec:
  dnsName: shop.customer.example
  dns: external
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `dnsName` | the full name, or a wildcard for one level | required | is a new object. The plan shows the old name going away |
| `dns` | `managed`, or `external`: we never write it | `managed` | in place |
| `visibility` | `public`, `internal` or `both` | `public`; `internal` inside an internal zone | in place |
| `to` | a resource whose address is answered, for a second name | the `Route` that lists this host | in place, visible after the old TTL |
| `records` | fixed records. Not for a type that `to` already fills | none | same |
| `ttl` | | 300 s | in place |
| `certificate.from` | `acme`, `internal`, `provider` (the cloud's own), `imported` (a `Secret`), `none` | by class; `none` without a `Route` | new one first, then swap, no downtime |
| `certificate.deliver` | workloads may receive the key through `uses` | `false` for public names | in place, shown as a risk |
| `adopt` | the values we expect to find and take over | none | once |
| `zone.authorities` | who may issue, published as CAA | two, from the class | the new one is added before the old one is removed |
| `zone.dnssec` | `keep`, `signed`, `unsigned` | `keep` | a workflow of days |
| `grants[].names`, `.paths` | exact names or a subtree; path prefixes, for `Route` | none; all paths | in place. Withdrawing a grant deletes nothing |
| `grants[].also` | `wildcardCertificate`, `TXT`, `MX`, `delegate` | none | in place |
| `provider` | typed: Route 53 routing policies, Cloudflare proxy | none | in place |

## 5. Classes

A class names a DNS service and a certificate source.

| | `dev` | `production`, own nodes | AWS | Google | Azure |
|---|---|---|---|---|---|
| Public DNS | nothing is published. The node resolver answers; `<name>.localhost` works in a browser | NSD on two or more sites, or hidden behind another operator's servers | Route 53 | Cloud DNS | Azure DNS |
| Certificates | internal authority | ACME, keys in our proxies | ACM for AWS load balancers, ACME for our proxies | Certificate Manager with DNS authorization, ACME for our proxies | ACME, handed over through Key Vault where needed |
| `survives`, for answers | nothing | zone; region with a second operator | region | region | region |
| `survives`, for changes | nothing | machine | region, after [about 60 minutes](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/accelerated-recovery.html) | not checked | not checked |
| `maxDataLoss` | all | none: names are in Git, records in the store | none | none | none |
| Idle memory *(est.)* | resolver 15 MiB | per node: resolver 2 × 15 MiB. Per cell: renewer 2 × 20 MiB. Per site: NSD 40 MiB | resolver, renewer | same | same |

Idle CPU is under 0.01 core per process *(est.)*. Any class can choose **Cloudflare** for DNS.

Managed certificates have traps that the classes must handle:
- **ACM** renews only while its validation CNAME [still exists and the certificate is in use](https://docs.aws.amazon.com/acm/latest/userguide/dns-renewal-validation.html). Google's works alike. That record belongs to the `Domain` and cannot be removed while the certificate exists.
- **Azure Front Door** can take [72 hours to deploy a new version of our certificate, and does not renew its own wildcards](https://learn.microsoft.com/en-us/azure/frontdoor/domain). We start three days earlier there.
- **Azure Application Gateway** [polls every four hours and disables a listener whose certificate is gone](https://learn.microsoft.com/en-us/azure/application-gateway/key-vault-certs). The old entry stays until the new one is seen in use.

**NSD**, our authoritative server, is BSD-licensed C from NLnet Labs, at 4.15.4 and changed last month (`7aa0fa7`). Knot DNS and PowerDNS do more, but are GPL.

## 6. How it works

### Writing a record, in every class
1. **Claim.** A name belongs to one `Domain`. The claim is a row with a unique key in our store, so a second one fails in the plan.
2. **Compare, then write.** Each change carries the exact old values, and the DNS service refuses if they differ. external-dns overwrites with `UPSERT` (`provider/aws/aws.go:767`, `b1adb1b`).
3. **Mark.** Azure metadata, a Cloudflare comment, or a TXT record `_kermanich.<name>` tells others that we own it. **The mark never gives us the right to delete.**
4. **Delete only if** a commit removes the name, the claim is ours, and the live value is the one we last wrote. Otherwise stop and report.
5. **Never publish an empty answer.** If a `Route` suddenly has no address, the last value stays and an alarm is raised.
6. **A brake:** a change that removes more than 10 records or 10% of a zone waits for a raised limit in Git.

| Service | How it refuses a stale write |
|---|---|
| Route 53 | `DELETE` old plus `CREATE` new in [one atomic batch; `DELETE` needs the same values](https://docs.aws.amazon.com/Route53/latest/APIReference/API_ChangeResourceRecordSets.html) |
| Cloud DNS | [atomic change, deletions must match exactly](https://docs.cloud.google.com/dns/docs/reference/rest/v1/changes) |
| Azure DNS | [`If-Match`, and `If-None-Match: *` for new records](https://learn.microsoft.com/en-us/azure/dns/dns-zones-records#etags) |
| Cloudflare | no condition found in the [API page](https://developers.cloudflare.com/api/resources/dns/subresources/records/methods/batch/). We read just before writing and accept a small race |

### Adopting existing records
Importing a zone writes nothing. Every record we did not create is listed as *unmanaged* and is never part of a delete. To take one over, `adopt` states the values it expects; equal values mean zero writes.

Records held by external-dns must be excluded there first. Until then the plan refuses. Its [documentation](https://kubernetes-sigs.github.io/external-dns/latest/docs/registry/txt) and its code (`plan/plan.go`) seem to disagree on what happens when only its marker is removed, so we do not rely on that.

### Delegation
- Grants on the zone's `Domain` follow the namespace tree and add up. A grant never takes a name that is already claimed.
- **A grant covers addresses only.** TXT, NS, CAA and wildcard certificates need an extra right, because each can be used to get certificates or to hand the name on. Names starting with `_acme-challenge` or `_validation-persist` cannot be granted.
- Checked in the plan, at commit, and by the cloud. [Route 53](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/specifying-conditions-route53.html), [Azure](https://learn.microsoft.com/en-us/azure/dns/dns-protect-zones-recordsets) and [Cloud DNS](https://docs.cloud.google.com/dns/docs/zones/iam-per-resource-zones) can limit a credential to single records, so the broker issues it for exactly those names. For Cloudflare I assume only the zone.

### Certificates
**The renewer** is a small process of its own, two copies per cell. It holds the ACME account key and a *standing order*: the names that the last commit allowed. **It renews without the core, Git or the store.**

- **Keys** are created in the renewer, replaced at every renewal, and never appear in Git, a plan or a log. Proxies receive them over mutual TLS, pass them to Envoy over a local socket, and keep a sealed copy on disk. With ACM and Certificate Manager the key stays in the cloud.
- **First issue** uses DNS-01, so the certificate exists before traffic arrives. **Renewal** uses HTTP-01 through our proxies, which needs no DNS credential, then DNS-01. Wildcards always need DNS-01.
- **DNS-01 never touches the real zone.** `_acme-challenge.<name>` is a lasting CNAME into a zone that holds only validation tokens. The renewer can write there and nowhere else.
- **Two authorities.** After a day of failures the second is tried. Self-hosted defaults are Let's Encrypt and [ZeroSSL](https://zerossl.com/documentation/acme/) (free, needs an account key). CAA records also name our accounts [where the authority supports it](https://letsencrypt.org/docs/caa/), so someone who takes over a name still gets no certificate there.
- **A budget per authority.** Let's Encrypt allows [50 new certificates per registered domain a week, and 5 for the same name](https://letsencrypt.org/docs/rate-limits/). Renewals that follow Renewal Information are exempt. The plan says "500 new names take 10 weeks, use a wildcard". `dev` never uses a public authority.
- **Internal names** get certificates from the installation's own authority, limited to internal zones. The renewer makes the key and asks the [courier](secret.md), which has OpenBao sign (engine `hosts-ca/`). This also works with the core down. With OpenBao down, renewal waits and the old certificate stays in use.

**Lifetimes shrink, and the safety margin with them:**

| From | [Let's Encrypt default](https://letsencrypt.org/upcoming-features/) | Public maximum | We renew with this much left |
|---|---|---|---|
| today | 90 days | 200 days | 30 days |
| Feb 2027 | 64 days | [100 days (March)](https://www.ssl.com/article/ssl-certificate-validity-changes-what-you-need-to-know/) | 21 days |
| Feb 2028 | 45 days | 100 days | 15 days |
| March 2029 | 45 days | [47 days](https://cabforum.org/2025/04/11/ballot-sc081v3-introduce-schedule-of-reducing-validity-and-data-reuse-periods/) | 15 days |

Let's Encrypt remembers a validation for 30 days now and [7 hours by 2028](https://letsencrypt.org/2025/12/02/from-90-to-45), so every renewal will validate again. Six-day certificates are never a default.

### Internal names
Every resource with an address gets its name by itself, without a `Domain` object:
```
orders.shop.eu-prod.internal              Service/orders in /shop, installation eu-prod
copies.orders.shop.eu-prod.internal       its ready copies
0.search.shop.eu-prod.internal            copy 0 of StatefulService/search
here.agent.shop.eu-prod.internal          the copy of NodeService/agent on this node
orders.postgres.shop.eu-prod.internal     Postgres/orders: other kinds carry their kind
```
- The zone is fixed at installation. The default is `<installation>.internal`, a suffix [reserved for private use](https://datatracker.ietf.org/doc/draft-davies-internal-tld/) by ICANN in 2024. A subdomain you own also works, and is better when companies may merge.
- Addresses are stable, so records change when resources change, not when copies do.
- Names do not contain a cell. The answer is the caller's cell if it has ready copies, otherwise the next.
- When a namespace moves, its old names stay as aliases until someone releases them.

**What programs see:**
```
nameserver 169.254.53.1
nameserver 169.254.53.2
search shop.eu-prod.internal
options ndots:1 timeout:1 attempts:2
```
Kubernetes sets `ndots:5` (`pkg/kubelet/network/dns/dns.go:45`, `1218fe6`): a name with fewer than five dots tries every search suffix first, up to 10 queries for one outside name. With `ndots:1` any name with a dot is asked [as it is, first](https://man7.org/linux/man-pages/man5/resolv.conf.5.html). The price: only `orders` works as a short name. `orders.shop` does not, because `.shop` is a real top-level domain. `uses` delivers full names.

**The resolver** is our own Rust process on every node. It answers internal names from a table on local disk, forwards the rest to the site's resolvers, and caches. It uses the protocol crates of Hickory DNS (MIT or Apache-2.0), but not its server, whose README [does not recommend production use](https://github.com/hickory-dns/hickory-dns/blob/main/bin/README.md). A site without resolvers runs two copies of Unbound (BSD).
- Queries go to a local address, without address translation or connection tracking.
- Two processes, one per address, upgraded one at a time.
- Expired outside answers are served for up to a day if upstream fails. It leaves DNSSEC validation to the upstream.

**Between nodes and clouds.** Names that a cloud network must resolve are copied into private zones there, one zone per exact name. A private `example.com` would [hide every public name not copied into it](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/hosted-zone-private-considerations.html). Route 53 now has a [fallback](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/hosted-zone-private-public-dns-fallback.html), but only in its advanced tier, and not for the apex or names under a wildcard.

**Kubernetes-style names.** The Helm importer rewrites the ones it finds (4 of 17 charts had them). For the rest, `kubernetesNames: true` on a namespace makes the resolver itself answer `x.y.svc.cluster.local`, `x.y.svc` and `x.y`. The plan warns when `x.y` hides a public name.

**Split horizon.** `visibility: both` is one object with two answers, so the plan shows both. It never shadows a whole zone. Avoid it when you can: two answers make every fault harder to explain.

### Serving a public zone ourselves
**We can. Do it when you must, and not alone.** Our servers are then the hidden source, and a second operator's servers answer the world through zone transfer. This needs no cloud account. Without one, the class counts as `production` only if its servers sit on two sites with different networks. DNSSEC is off in the first version, because the BSD-licensed signer we would use, Cascade, is [a beta not meant for production](https://nlnetlabs.nl/news/2026/Jun/05/cascade-beta1-released/). The names of kermanich's own API, Git server and registry must not live in a zone that only this installation serves.

### Records that point at nothing
- An address or cloud endpoint **cannot be released while one of our records points to it**. The order is fixed: remove the record, wait for the TTL, release the address. The same holds for NS records of a subzone.
- Where a cloud has linked records, we use them. An Azure alias [empties itself when its target is deleted](https://learn.microsoft.com/en-us/azure/security/fundamentals/subdomain-takeover).
- A daily check, unmanaged records included, reports names that point to cloud resources we cannot find. It never deletes them.

## 7. Operations

| Day | Operation | Effect | Loses data? |
|---|---|---|---|
| 1 | `import` a zone, `adopt` names | acts, changes status | no |
| 1 | `issue` before a cutover, `check` the parent zone | acts, changes status | no |
| 2 | `renew` with a new key | acts, changes status | no |
| 2 | `revoke` | acts. Issues a new one first, unless forced | no, but a forced one is an outage |
| 2 | change authority | changes the spec | no |
| 2 | `handover` a name to another namespace | acts on both claims in one step; the record stays | no |
| 2 | `freeze` a zone | holds an expiring claim; renewals go on | no |
| 2 | `sign`, `unsign` (DNSSEC) | changes the spec, then waits for the parent's TTL | no |
| 3 | `migrate` a zone to another DNS service | new resource, proposes a cutover | no |
| 3 | `retire` a name | acts. Old values are kept for 30 days, the claim for 7 | no |
| 3 | **`retire` a zone or the internal authority** | acts | **yes, needs a signature** |

Deleting a zone counts as data loss: unmanaged records go with it, and a new zone may get other name servers, which only the registrar entry can repair.

## 8. Swapping the class

- **Certificates: live.** The new one is issued and checked before the old one leaves.
- **Public DNS: planned migration.** Copy all records including unmanaged ones, ask both services every question and compare, lower TTLs, change the name servers at the parent, wait for its TTL, then retire. A person often does the step at the registrar.
- **Renaming the internal zone: avoid.** Everything gets a new name, with the old ones as aliases.

## 9. When things fail

| What fails | What keeps working, and for how long |
|---|---|
| Core, Git, store | All names, without limit. Certificates renew over HTTP-01. Wildcards and private names with public certificates need a DNS credential from the broker, so they last **at least 30 days today, 15 from 2028** |
| Renewer, both copies | the same 30 or 15 days at worst, 90 or 45 at best. With a quarter left, the edges renew by themselves, as [`Route`](route.md) plans, but not wildcards |
| One authority | nothing to notice; the second takes over |
| One resolver process | one second of delay for programs that ask it first |
| Both on a node | new lookups fail on this node only. They restart from disk, and no new copies are placed there meanwhile |
| Upstream DNS | internal names unaffected, known outside names for up to a day |
| DNS service cannot be changed | answers continue, changes wait |

**Public certificates are the one exception to README rule 10, "without time limit".** We can make the limit long and loud, not remove it.

**Who is warned.** Limits are shares of the lifetime, because lifetimes shrink:

| Left | 90-day certificate | 45-day | Who |
|---|---|---|---|
| any | a failure that cannot heal by itself: name points elsewhere, CAA forbids it, grant gone | same | namespace owner, at once |
| 25% | 22 days | 11 days | owner and platform team |
| 15% | 13 days | 6 days | both, daily |
| 8% | 7 days | 3 days | on-call |

Two checks look at the certificate **actually served**, not at the one we stored: one from the proxies, and one from another installation or an outside monitor, because a dead installation cannot warn about itself.

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| An external-dns upgrade changed a library. Updating one record then deleted all records of that type; one user reports about 4,000 they did not manage. Clusters that share one owner ID also delete each other's records | [external-dns #2931](https://github.com/kubernetes-sigs/external-dns/issues/2931), [its operations guide](https://kubernetes-sigs.github.io/external-dns/latest/docs/advanced/operational-best-practices) | Exact old values in every write, a brake on mass deletes, unmanaged records out of reach. The claim is in our store, not in DNS |
| **AWS, Oct 2025:** a slow worker applied an old DNS plan after its freshness check had gone stale. Cleanup then emptied DynamoDB's record, and automation could not repair it | [AWS report](https://aws.amazon.com/message/101925/) | The check happens inside the DNS service's write. Never an empty answer |
| **Bazel, Dec 2025:** a Google-managed certificate covered many names. One was removed from DNS, renewal failed silently for a month, then 13 hours down | [post-mortem](https://blog.bazel.build/2026/01/16/ssl-cert-expiry.html) | One resource, one name per certificate, a warning at the first failure that cannot heal |
| **Zalando, Jan 2019:** retries met `ndots:5`, CoreDNS ran out of memory, the whole cluster lost DNS. Monitoring needed the same DNS | [post-mortem](https://kubernetes-on-aws.readthedocs.io/en/latest/postmortems/jan-2019-dns-outage.html) | `ndots:1`, a resolver on every node, a warning path outside the installation |
| Lookups delayed by 5 seconds; one cause is a kernel race in connection tracking. A cache per node helps, until its only process crashes | [kubernetes #56903](https://github.com/kubernetes/kubernetes/issues/56903), [Contentful](https://www.contentful.com/blog/2020/01/07/coredns-nodecache-blog) | No tracking on the path, and two processes |
| **OpenAI, Dec 2024:** service names needed the control plane. Caches hid the fault for 20 minutes, then everything failed | [write-up](https://status.openai.com/incidents/ctrsv3lwd797/write-up) | Names come from local disk and never expire |
| Let's Encrypt blocked old cert-manager versions in 2019 for constant excessive traffic | [announcement](https://community.letsencrypt.org/t/blocking-old-cert-manager-versions/98753) | Retries slow down to once a day per name. Unlike in cert-manager, a changed spec does not reset the wait |
| **Let's Encrypt, May 2026:** no certificates for about 2.5 hours (duration second-hand). It ended expiry e-mails in June 2025 | [notice](https://community.letsencrypt.org/t/2026-05-08-gen-y-cross-certified-subordinate-cas-missing-serverauth-eku/247105), [duration](https://mysites.guru/blog/lets-encrypt-issuance-halted-2026-05-08/), [e-mails](https://letsencrypt.org/2025/01/22/ending-expiration-emails) | Two authorities, a third of the lifetime as margin, our own warnings |
| **DNSSEC:** Slack met a Route 53 bug with wildcards, and undoing it made things worse for up to 24 hours. A failed key change broke `.de` for about three hours in May 2026 | [Slack](https://slack.engineering/what-happened-during-slacks-dnssec-rollout/), [Cloudflare on .de](https://blog.cloudflare.com/de-tld-outage-dnssec/) | Never on by default. Undo waits for the parent's TTL. Serve stale answers |
| Criminals take over names that point to deleted cloud resources, at the US CDC among others. A study found 20,904 such hijacks | [Infoblox](https://www.infoblox.com/blog/threat-intelligence/cloudy-with-a-chance-of-hijacking-forgotten-dns-records-enable-scam-actor/), [study](https://arxiv.org/abs/2403.19368) (abstract) | Record first, address second. CAA names our accounts. Daily check |
| Route 53 answers everywhere, but changes depend on one region, and an account gets [10 requests a second](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/throttling-api-requests.html) | [AWS](https://docs.aws.amazon.com/Route53/latest/DeveloperGuide/accelerated-recovery.html) | No failover by DNS change. Accelerated recovery on for every public zone. One writer per zone, in batches |
| **Facebook, Oct 2021:** its DNS servers withdrew themselves together when they lost the data centres | [report](https://engineering.fb.com/2021/10/05/networking-traffic/outage-details/) | Self-hosted zones need servers in two networks, better two operators |

## 11. Prior art read

| Source | Taken | Different here |
|---|---|---|
| external-dns `b1adb1b`: `plan/plan.go`, `provider/aws/aws.go`, `docs/registry/txt.md`, `docs/advanced/`, `docs/proposal/009` | plan of creates, updates and deletes; batches | claim in our store, conditional writes, deletes only on an explicit order. There, a missing source object is a delete |
| cert-manager `533084f`: `trigger_controller.go`, `renewaltime.go`, `feature/features.go`, `design/20260304.certificate-acme-ari.md` | growing waits after failures, new key each time, fallback when Renewal Information fails | Renewal Information always on (there: alpha, off), second authority, renewal without an API server |
| Kubernetes `1218fe6`; KEP-1024 (`enhancements` `c8f520d`); DNS specification (`kubernetes/dns` `618ea77`) | resolver per node, no connection tracking, record shapes | `ndots:1`, no central server behind it, two processes from the start |
| Let's Encrypt [integration guide](https://letsencrypt.org/docs/integration-guide/) | renew at one third left, durable storage first, spread the load | warnings as shares of the lifetime |
| Hickory DNS `515a047`, NSD `7aa0fa7` | protocol crates; authoritative server | own resolver around the crates |

## 12. Hardest problems and cost

1. **One name served by several installations**, such as `api.example.com` from two regions. The zone's home installation writes the record, and the others report addresses through the state repository. That is slow, and the home is a weak point. It needs its own design with `Route`.
2. **Renewing wildcards with the broker down.** Solved only by `dns-persist-01`.
3. **Own DNS code on every node.** Every lookup passes through it, and small differences hurt: [a changed order of CNAME answers](https://blog.cloudflare.com/cname-a-record-order-dns-standards) at Cloudflare broke clients in January 2026. It needs fuzzing and tests with glibc, musl and Go.

Effort *(est.)*: records with Route 53 and adoption 5 weeks, renewer 6, node resolver 5, each further DNS service 1 to 2, self-hosted zones 4.

## 13. Needs from others

- **`Route`:** answer HTTP-01 on port 80 on every edge; report addresses and the certificate it serves; keep an address until we release it. The weighted DNS steps it wants work with Route 53 and Cloud DNS, not with NSD. We do not remove a dead edge from DNS while the core is down.
- **`Service`, `StatefulService`, `NodeService`:** a stable address per cell, per copy and per node, and "this cell has ready copies".
- **`NetworkPolicy`:** rules for outside names that both resolver processes can share.
- **`Identity`:** our authority's certificate in every workload's trust bundle.
- **`Secret`:** imported certificates, a backup of the ACME account key, and sealed storage on a node that opens without the core.
- **`Telemetry`:** a warning path outside the installation.
- **Core:** unique claims across namespaces and cells; credentials limited to single records; "cannot be released while referenced"; the brake per zone; standing orders that outlive the core.

## 14. Open questions

1. **Names collide across kinds.** The README makes names unique per kind, so `Service/orders` and `Postgres/orders` both want `orders.shop…`. *Recommended: the three long-running workload types share the short form and may not repeat a name; others add their kind; kind names are forbidden as namespace names.*
2. **README rule 5 and TLS.** Programs should never see a vendor's host name, but a managed database may present a certificate for that name only, and strict checking of ours then fails *(not checked per product)*. *Recommended: the class says whether it can present our name. Where it cannot, `uses` also delivers the name to verify.*
3. **A separate `Zone` kind?** A zone and a name have different owners. *Recommended: one kind, because only `zone` and `grants` differ. Split later if platform teams find it confusing.*
4. **Second authority without a cloud account.** ZeroSSL does not publish its limits. *Recommended: two authorities for `production` anyway; a solo setup may accept one with a warning.*
5. **Default internal zone.** *Recommended: `<installation>.internal`, asked at installation, because changing it later is painful.*
