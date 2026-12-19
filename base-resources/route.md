# Route

Designed 2026-12-19. Nothing here was tested. Numbers marked *(est.)* are my estimates. Timings without a source are design targets. Facts are cited in place or in section 11.

## 1. What it is

A `Route` says: traffic for this host name goes to this `Service`. One object is enough. TLS, the HTTP-to-HTTPS redirect, the DNS record and the certificate follow from it.

Behind it stands a second kind that application teams never write: **`Entry`**, the shared way in. It holds addresses, ports, edge nodes and how outside traffic reaches them. The platform team owns one or two per installation.

It is not:
- traffic between services inside (`Service`),
- DNS records or certificates (`Domain`),
- the source of traffic shares between versions (`Service`),
- a CDN, a web application firewall or protection against large floods. Put a provider in front for those and list it in `Entry.trustedProxies`.

## 2. Contract

| Protocol | First version |
|---|---|
| HTTP/1.1, HTTP/2, WebSocket, gRPC over TLS 1.2 and 1.3 | yes |
| TCP by port, TLS passthrough by server name | yes |
| HTTP/3, UDP | second version |

## 3. Example

What a normal user writes:

```yaml
kind: Route
name: orders
spec:
  hosts: [orders.example.com]
  to: Service/orders
```

With path rules:

```yaml
kind: Route
name: shop
spec:
  hosts: [shop.example.com]
  sticky: version
  rules:
    - match: {path: /api/}                 # prefix, by whole path segments
      to: {ref: Service/api, port: http}
      timeout: 20s
      limit: {per: client, rate: 50/s, burst: 100}
    - match: {path: /admin/}
      auth: {external: Service/login}
      to: Service/admin
    - to: Service/web
```

What the platform team writes once:

```yaml
kind: Entry
name: public
spec:
  class: production
  addresses: [203.0.113.10, 203.0.113.11, "2001:db8::10"]
  nodes: {groups: [edge]}
  announce:
    bgp: {asn: 64512, peers: [{address: 10.0.0.1, asn: 64500}], bfd: true}
  tcpPorts: 10000-10100
  allow: [/shop, /orders]                  # namespaces that may attach
```

A namespace has a default `Entry`, inherited down the tree, so a Route only names one when it wants another.

## 4. Fields

All Route changes happen in place, without restarts and without dropping connections, unless noted.

| Field | Meaning and default |
|---|---|
| `hosts` | exact names or `*.name`. Changing one moves the claim (section 6) |
| `to` | target `Service`. Short form for one rule. Never a weight |
| `entry` | default from the namespace. Changing it is a live swap (section 8) |
| `rules[].match` | `path` (exact, or prefix when it ends in `/`), `method`, `headers`, `query`. **No regular expressions in the first version** |
| `rewrite`, `redirect`, `headers` | replace prefix or host; 301/302/307/308; set or remove |
| `timeout` | 60s for a whole response. Not applied to WebSocket, gRPC streams or event streams |
| `idleTimeout` | 5m, the only limit for those streams |
| `retry` | default: one retry on another copy, only when no connection could be made. Retrying on a status code is opt-in, limited to safe methods, and capped at 20% extra requests per service |
| `maxBody` | no limit; 413 above it |
| `sticky` | `none`, `version` or `copy` |
| `auth` | `jwt` (issuer, audience) or `external` (ask a `Service`). OIDC login built into the edge: second version. Until then, put a login proxy behind `external` |
| `limit` | token bucket per client address or header, counted **per edge node**, so the real total is up to *n* times higher |
| `clientCert` | CA for client certificates |
| `http` | `redirect` (default), `serve`, `off` |
| `tls: passthrough`, `tcp: {port}` | no path rules allowed |

`Entry` owns what a Route must not touch: `addresses`, `nodes`, `announce`, `trustedProxies`, minimum TLS version, connection limits, upper bounds for timeouts and body size.

**There is no raw proxy configuration field, not even in `provider`.** The cost: somebody will need a feature we do not have. They can run their own proxy as a `Service` behind `tls: passthrough`.

## 5. Classes

The class belongs to the `Entry`, because the proxy and addresses are shared.

| Class | Implementation | Survives | Memory when idle *(est.)* |
|---|---|---|---|
| `dev` | one Envoy on localhost, `*.localhost` names, local CA | process | 60 MiB |
| `production` | Envoy on at least 2 edge nodes, with BGP, L2, an existing router, or DNS | machine; zone if edges and routers span zones | 130 MiB per edge: Envoy 80, our agent 20, GoBGP 30 |
| `aws`, `gcp`, `azure` | the cloud's **layer 4** load balancer (NLB, passthrough NLB, Azure Load Balancer) in front of the same Envoy | zone | same, on at least 2 nodes |
| `aws-alb`, `gcp-alb` | the cloud's layer 7 load balancer straight to the copies | zone; region with `gcp-alb`, if the `Service` runs in several | 0 |

No class holds data, so `maxDataLoss` does not apply. `maxDowntime` depends on `announce` (section 6). Open connections on a lost edge break in every class. Idle CPU is below 1% of a core *(est.)*.

**Layer 4 plus our Envoy is the default in clouds.** In the Gateway API v1.6 conformance reports, the AWS controller supports 4 of 26 optional HTTP route features and GKE 7, while Envoy Gateway supports all ([our count](../research/abstraction_patterns.md)). Keeping the same proxy keeps the same behaviour. It costs two nodes. The layer 7 classes suit installations without nodes.

### What maps to the cloud's layer 7 products

"None found" means no such field in the provider documentation I read (section 11).

| Feature | AWS ALB | Google ALB | Azure Application Gateway v2 |
|---|---|---|---|
| Split from `Service` | yes, at most 5 target groups per rule | yes | **none found** |
| `sticky: version` | yes, by cookie | [no: the split overrides affinity](https://docs.cloud.google.com/compute/docs/reference/rest/v1/urlMaps) | no |
| Timeout and retry per rule | none found | yes | timeout only |
| Rewrite | yes | yes | yes |
| gRPC | yes | yes | no, [always HTTP/1.1 to the copies](https://learn.microsoft.com/en-us/azure/application-gateway/application-gateway-faq) |
| OIDC login | yes | through Identity-Aware Proxy | none found |
| Rate limit | needs AWS WAF | needs Cloud Armor | needs its WAF |
| HTTP/3 | none found; NLB passes QUIC through | yes | no |
| `external`, `maxBody` | none found | not checked | not checked |
| TCP, passthrough | NLB instead | passthrough NLB instead | preview |

The plan rejects a Route that uses a feature its class lacks. It never drops one silently.

**No Azure layer 7 class.** Application Gateway has no weights, so it cannot follow a rollout. Application Gateway for Containers has them, but its Azure API has no route objects; routes exist only in a Kubernetes API, which we do not have. Front Door takes far too long to change (section 10). All three stay available as concrete types.

## 6. How it works on our own nodes

### Proxy: Envoy

| | Licence | Config changes | HTTP/3 | Verdict |
|---|---|---|---|---|
| **Envoy** 1.40 | Apache-2.0 | all through an API, no reload | yes | chosen. Quarterly releases, 12 months of fixes |
| Pingora 0.9 | Apache-2.0 | we write the proxy ourselves | [open since 2024](https://github.com/cloudflare/pingora/issues/95) | a library, not a proxy. Two critical request smuggling advisories in March 2026 |
| HAProxy | GPL-2.0 core | runtime API for servers, reload for the rest | yes | licence does not suit what we ship |
| Caddy, Traefik | Apache-2.0, MIT | API | yes | healthy; not examined in depth. Both are written in Go |

Envoy's price is frequent patching: 38 security advisories in 2026, 17 of them high or critical. Upgrading all edges within a day must be routine.

### Parts on an edge node
- **Edge agent** (Rust, ours) receives compact rows from the core, translates them into Envoy's configuration protocol (xDS) and serves them over a Unix socket. It builds typed messages, never text.
- **Envoy**, on the host network.
- **GoBGP** (Apache-2.0, monthly releases, also used by Cilium and kube-vip) for BGP. FRR is GPL-2.0. RustyBGP speaks the same API and could replace it, but ships nightly builds only.

The agent keeps the last good configuration, copy addresses and keys on disk, encrypted for that node. An edge can restart with the core gone.

### How traffic arrives

| `announce` | Traffic uses | New connections work again after a lost machine |
|---|---|---|
| `bgp` | all edges; routers spread flows | about 1 s with BFD, a fast liveness check (3 × 300 ms); 9 s by hold timer without it *(est.)* |
| `l2` | one edge per address, so use several addresses | about 4 s: [VRRP](https://www.rfc-editor.org/rfc/rfc9568.txt) default is 3 missed 1 s messages plus up to 1 s |
| `external` | your router or load balancer, which checks our health URL | whatever your device does |
| `dns` | all edges, one record each | minutes; some resolvers ignore the lifetime. While the control plane is down, a dead edge stays in DNS, because `Domain` does not change records then |

We implement VRRP ourselves, because keepalived is GPL-2.0. Two edges briefly holding one address does no harm: edges share no state. Addresses are spread over edges by hash, and no core is needed for a takeover.

**Losing or adding an edge with BGP can break connections on healthy edges too**, because routers re-hash flows. We accept this first and recommend resilient hashing on the router. A flow-preserving layer like GitHub's GLB Director comes with our eBPF datapath.

### Who gets a host name
Gateway API lets the oldest object win ties. Recreating an object then changes the winner, and the loser only learns from a status. Ours:
1. `Domain` grants a namespace a host, or a host plus path prefix. Without a grant, the plan fails.
2. Each `(entry, host, match)` is a **claim**, unique in the store, written in the same commit as the Route. A second claim fails in the pull request. Nobody is overridden.
3. Between different matches: exact host before wildcard, exact path, longest prefix, then most conditions.
4. `transfer` hands a claim to another namespace in one commit, without a gap.
5. A deleted claim stays reserved for that namespace for 7 days, so nobody else can pick up its traffic.

Certificates and host names are not in `Entry`, so teams never edit a shared object.

### Two speeds for changes
- **Routes, certificates, Entry settings: slow, about a minute *(est.)*.** A throwaway Envoy process on the edge loads them first. Then one edge serves them, gets a test request per changed host, and the rest follow. If Envoy rejects an update, the agent applies Routes one by one, keeps the last good version of the bad one, and reports it on that Route. Three good snapshots are kept, and a new one counts as good only after 10 minutes of real traffic.
- **Copies and version split: fast, about a second *(est.)*, to all edges.** An update that would leave a service with no copies is refused if it had some before.

### Following the version split
Each version is its own group in Envoy. `Service` publishes shares out of 10,000, newest version first. Route never stores a number.

- `sticky: version`: the edge sets a cookie with a random value. That value, not a dice roll per request, picks the version. Raising 10% to 25% only moves users forward; nobody flips back. At 0% every new request leaves at once, so a rollback works. Envoy supports this directly (`use_hash_policy` in `WeightedCluster`).
- `sticky: copy`: the same, plus a preferred copy inside that version while it lives.
- TCP and passthrough split per connection.

### Client address
`X-Forwarded-For` from outside is discarded unless the sender is in `trustedProxies`. With BGP, L2 and DNS the edge sees the real address. With `external`, use PROXY protocol v2.

### Status
One line answers "does it work?", per host: DNS points here, certificate valid until, claim held, 3 of 3 edges on the current version, copies reachable. Only changes are stored.

## 7. Operations

| Day | Operation | Effect |
|---|---|---|
| 1 | `import` Ingress or HTTPRoute files | creates Routes; reports snippets and regular expressions |
| 1 | `check`: request each host at the new address, before DNS points there | status only |
| 2 | `explain <url>`: entry, claim, rule, service, version | reads only |
| 2 | `drain` an edge: withdraw addresses, let connections finish, 10 min limit | claim that expires |
| 2 | `upgrade` the proxy: drain, replace, next edge | status only |
| 2 | `block` an address range or path, at once on all edges | claim that expires, 24 h |
| 2 | `trace` one host for 10 minutes | opens a session |
| 3 | `transfer` a host or path | changes both specs in one commit |
| 3 | `move` to another Entry | new side, then proposes a cutover |
| 3 | `retire` an address | refused while a DNS record in `Domain` still points to it |

None of these loses stored data, so none needs a signature. Deleting a Route deploys on merge, but the plan shows how many requests it served in the last 24 hours.

## 8. Swapping the class

**Live.** Both sides run side by side:
1. Build the new Entry, with the same claims and certificates.
2. Run `check` against its addresses.
3. Lower the DNS lifetime to 60 s and wait out the old one.
4. Move DNS in steps: 10, 25, 50, 100%. Our own DNS server (NSD) has no weights, so there the step goes from 0 to 100%.
5. Keep the old side until it has had no requests for 24 hours, or a person ends it. A clock alone is not enough: one study found [8.74% of resolvers stretching lifetimes](https://vtechworks.lib.vt.edu/items/ffad149a-0fa0-464c-ba29-eb6607c60ebf).

A rollback moves DNS back. If both Entries can announce the same address, as between two BGP edge groups, DNS stays untouched. Sticky cookies survive a swap between Envoy classes; with ALB, users are assigned a version again.

## 9. When things fail

| Failure | What happens |
|---|---|
| Core, Git or state store down | edges serve without time limit. Routes never expire. No new Routes, copies or splits |
| Core down **and** a node dies | after 30 s without the core, edge agents check the copies themselves and skip dead ones |
| Edge machine lost | section 6 |
| Envoy hangs | the agent withdraws the address after 1 s. This is the **only** reason an edge withdraws by itself; unhealthy services or a missing core never are |
| Most copies look unhealthy | below 50% healthy, Envoy ignores health and uses all copies ([default](https://www.envoyproxy.io/docs/envoy/latest/intro/arch_overview/upstream/load_balancing/panic_threshold)) |
| Edge cannot follow while the core is up | alarm after 60 s |

### Certificates during a long outage
Let's Encrypt certificates shrink to [45 days in February 2028](https://letsencrypt.org/2025/12/02/from-90-to-45). With renewal at two thirds, an outage of over 15 days would break TLS. That violates "no time limit". So:
- With less than a quarter of the lifetime left, edges renew **by themselves**. Each holds an ACME account used only for its Entry.
- Any edge can answer the CA's HTTP-01 check for any other, because the answer is just the CA's token plus the account key's fingerprint ([RFC 8555, 8.1](https://www.rfc-editor.org/rfc/rfc8555)). Edges need no contact with each other. Port 80 must be open.
- Each edge orders its own certificate with its own key, in a fixed order with pauses: the CA allows [5 identical ones per 7 days](https://letsencrypt.org/docs/rate-limits/), refilled one by one. That covers about a dozen edges *(est.)*.
- **Wildcards cannot be renewed this way.** Edges order certificates for the exact host names in use instead. The permanent DNS record (`dns-persist-01`) would solve it, but in June 2026 Let's Encrypt [put production on hold](https://community.letsencrypt.org/t/dns-persist-01-deployment-status-and-timeline/246468).

## 10. What operating this has taught others

| What happened | Decision here |
|---|---|
| **ingress-nginx, March 2025.** Annotations ended up in a text configuration; anything on the pod network could take over the cluster through the validation step, and the controller could read every Secret ([post](https://kubernetes.io/blog/2025/03/24/ingress-nginx-cve-2025-1974/)) | No raw config. Typed messages, not templates. Validation runs on the edge, not in the core. An edge holds only its own keys |
| **ingress-nginx retired, March 2026.** One or two spare-time maintainers; "yesterday's flexibility has become today's insurmountable technical debt" ([post](https://kubernetes.io/blog/2025/11/11/ingress-nginx-retirement/)) | Project health is a selection criterion. The proxy stays behind our own types |
| **One broken Ingress** made the whole file invalid, so "no more ingresses will be taken into account" ([docs](https://github.com/kubernetes/ingress-nginx/blob/main/docs/how-it-works.md)) | A bad Route is set aside alone |
| **Regex on one Ingress** silently changed matching for every path of that host ([post](https://kubernetes.io/blog/2026/02/27/ingress-nginx-before-you-migrate/)) | No regex in the first version; no setting reaches beyond its rule |
| **Slack** kept old HAProxy processes for hours after each reload because of WebSockets, and moved to Envoy in weighted DNS steps ([post](https://slack.engineering/migrating-millions-of-concurrent-websockets-to-envoy/)) | Nothing reloads. Same swap steps |
| **Slack, May 2020.** The program updating HAProxy's server list failed unnoticed, and the alarm for it was broken ([post](https://slack.engineering/a-terrible-horrible-no-good-very-bad-day-at-slack/)) | Each edge reports the version it runs; lag is an alarm |
| **Cloudflare, 18 Nov and 5 Dec 2025.** Configuration reached all proxies within minutes or seconds and broke them ([1](https://blog.cloudflare.com/18-november-2025-outage/), [2](https://blog.cloudflare.com/5-december-2025-outage/)) | One edge first, for everything except copies, split and `block` |
| **Azure Front Door, Oct 2025.** Failure showed only after the health gates passed, so the bad state also replaced the "last known good". Propagation went from 5–10 to about 45 minutes ([post](https://techcommunity.microsoft.com/blog/azurenetworkingblog/azure-front-door-implementing-lessons-learned-following-october-outages/4479416)) | Throwaway process first, three snapshots, 10 minutes before "good". No Front Door class |
| **AWS, 20 Oct 2025.** Flapping NLB health checks removed healthy capacity until engineers switched automatic failover off ([summary](https://aws.amazon.com/message/101925/)) | Health checks cannot remove more than half; an edge withdraws only for its own proxy |
| **Railway, May 2026.** Edge route caches expired while the control plane was down; running workloads returned 404 ([post](https://blog.railway.com/p/incident-report-may-19-2026-gcp-account-outage)) | Routes on the edge have no expiry |
| **AWS load balancer controller.** New pods are ready before the target group knows them; a fast rollout leaves no usable target ([docs](https://kubernetes-sigs.github.io/aws-load-balancer-controller/latest/deploy/pod_readiness_gate/)) | `Service` waits until the edge confirms (section 13) |
| **ALB limits:** 100 rules, 25 extra certificates, 5 target groups per rule ([quotas](https://docs.aws.amazon.com/elasticloadbalancing/latest/application/load-balancer-limits.html)). Sticky users [stay with the group in their cookie](https://docs.aws.amazon.com/elasticloadbalancing/latest/application/rule-action-types.html) | The plan counts against quotas. A rollback removes the group from the rule, not just its weight |
| **Retries at several layers** can multiply load 243 times ([AWS](https://builder.aws.com/content/3EumjoZascWd1oZiEgL8ORlv3qE/timeouts-retries-and-backoff-with-jitter)) | One retry, connection failures only, with a budget |
| **MetalLB.** L2 sends all traffic of an address through one node; with BGP, a node change can reset most connections ([L2](https://metallb.io/concepts/layer2/), [BGP](https://metallb.io/concepts/bgp/)) | Several L2 addresses; documented break; flow-preserving layer later |
| **Envoy, 2026.** 3 advisories in its OAuth2 filter and 4 in HTTP/3 ([list](https://github.com/envoyproxy/envoy/security/advisories)) | OIDC login and HTTP/3 wait for the second version |

I found no detailed public post-mortem about MetalLB or another bare-metal entry layer, so that part rests on documentation.

## 11. Prior art read

The local Gateway API clone was empty; I read it on GitHub.

- **Gateway API**, `99a47c3c33d4`: `apis/v1/httproute_types.go`, `gateway_types.go`, GEPs 713, 1494, 1619, 1713.
  - *Right, and taken:* separate owners for entry and routes, typed feature tiers with conformance tests, grants across namespaces, no silent feature loss.
  - *Wrong:* HTTPS with a redirect takes at least a Gateway, two HTTPRoutes and a certificate. Attached policies have an admitted "discoverability problem" (GEP-713). `Gateway` became a point of contention because certificates lived in it, so `ListenerSet` was added (GEP-1713). Authentication, sticky sessions and retry budgets are still experimental, DNS is provisional, and I found no proposal for rate limits or body size. Envoy Gateway fills the gap with five policy kinds of its own (`envoyproxy/gateway`, `01556dfc50da`).
  - *Different:* sticky sessions there "MUST NOT override" the traffic split (GEP-1619), so a user can flip between versions on every request. Ours cannot.
- **Kubernetes enhancements**, `c8f520d67403`: KEP-1669 and KEP-3836. Traffic is lost when a node leaves before the load balancer notices. We withdraw first and drain afterwards.
- **ingress-nginx**, `dbb11b92ddb7`: `docs/how-it-works.md`.
- **Envoy** 1.40.2, `b2d89e0ae539`: `route_components.proto`, `RELEASES.md`, edge best practices (our defaults), hot restart. Hot restart does not handle HTTP/3 gracefully, so we drain and replace edges.
- **GoBGP** `docs/sources/bfd.md`, **GLB Director** readme.
- **Terraform providers, documentation only**: aws `2e4ba701d503`, google `e0751db135cc`, azurerm `0c50f4d4a0b4`. **Azure API specs** `da3bbe59ba9d`: `ServiceNetworking/stable/2026-03-01`.

## 12. Hardest problems and cost

- **Flow stability with BGP.** Needs our own layer 4 forwarding. Until then, every edge change resets some connections.
- **Floods.** Without a cloud, capacity is your uplink. No software here changes that.
- **`maxBody`** without buffering whole requests needs a small Envoy module of our own (Rust is supported).
- **Edge keys.** An edge holds private keys and a limited ACME account. Run edges on dedicated nodes in production.
- **Several installations** behind one host name are steered by DNS in `Domain`. A shared address across regions is not covered.
- **Fixed cost:** two edge nodes, and Envoy patches at least quarterly.

## 13. Needs from others

- **`Service`:**
  - a copy counts as available only when its edges confirm it is reachable, and an old copy stops only after they confirm its removal. Missing confirmation pauses the rollout;
  - shares out of 10,000, newest version first;
  - copy addresses that edges can reach directly.
- **`Domain`:**
  - grants for a host plus path prefix, not only whole names;
  - weighted DNS steps, where the DNS service has them;
  - the same certificate on two Entries at once;
  - one ACME account per Entry for emergency renewal, with a CAA record limiting issuance to our accounts;
- **`NodeService`:** one-at-a-time replacement with a drain step.
- **`NetworkPolicy`:** a Route implies permission from the edge to its `Service`.
- **`Identity`:** one per `Entry`, carried by its edges.
- **`Secret`:** keys on disk, encrypted per node.
- **`Telemetry`:** requests, errors and latency per Route and version, for rollout checks, for plans and for retiring the old side.
- **Core:** unique claims, kept in the cell that owns the `Domain`; the revision each edge has confirmed, stored only when it changes.

## 14. Open questions

1. **Add `Entry` as a supporting kind?** The README puts `class` on every object, which does not fit a shared proxy with addresses of its own. *Recommended: yes*, owned by the platform team, not counted as a base resource.
2. **In clouds, layer 4 plus our Envoy as the default?** Same behaviour everywhere, against running two nodes. *Recommended: yes*, with `aws-alb` and `gcp-alb` as a choice.
3. **May edges renew certificates alone during an outage?** It puts a limited ACME account on edge nodes. *Recommended: yes.* Whoever controls an edge can already pass the CA's check for the hosts pointing at it.
4. **Ship without flow-preserving load balancing?** *Recommended: yes*, stated in the class promises, and make it the first eBPF feature.
5. **Is deleting a busy Route really free of approval?** It loses no data but causes an outage. *Recommended: no signature*, but require the author to confirm when it served traffic in the last 24 hours.
