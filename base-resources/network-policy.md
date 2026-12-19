# NetworkPolicy

## 1. What it is

`NetworkPolicy` decides who may open a connection to whom. Most permissions never appear in one: a `uses` entry in a workload already is the permission. A written policy is for four cases:

1. Outside addresses that reach a workload without going through a `Route`, such as an office network.
2. Outside destinations shared by a whole namespace.
3. Limits that an organisation sets for everything below a namespace.
4. Switching a namespace between reporting and enforcing.

It is not:
- **A check of HTTP paths or users.** That belongs to `Route` or the program.
- **Permission to use a resource in another namespace.** That is a grant on the target. With `uses` it opens the connection, without a policy.
- **Access for administrators.** `exec` and `port-forward` are sessions through the API, opened by the node agent inside the copy's network.

## 2. Contract

TCP, UDP and SCTP over IPv4 and IPv6, by workload identity on both ends. Replies and related ICMP messages are always allowed. Programs need no change.

A connection is allowed when **a permission exists and no deny matches**. Order never matters, and there are no priorities. Permissions come from `uses`, from a `Route` to its target, from `allow` in a policy, and from being a copy of the same workload.

**The default is closed**, in both directions, inside a namespace too, and for outside destinations. Only that keeps `uses` complete, and the plan needs complete `uses` to list affected dependents. The cost: every dependency must be declared once.

Four paths are always open, so nobody can forget them: DNS to the node's resolver, the node's health checks, the node's log and metric intake, and the credential endpoint of `Identity`.

## 3. Example

What most users write is no policy at all:

```yaml
kind: Service
name: checkout
spec:
  uses:
    - {ref: Postgres/orders, as: DB}
    - {host: api.stripe.com, port: 443}     # proposed addition to `uses`, see question 2
```

A namespace with an exception:

```yaml
kind: NetworkPolicy
name: office
spec:
  allow:
    - from: {addresses: [10.20.0.0/16]}
      to: Service/admin
      port: 8443
      why: support staff, until the new portal is live
      until: 2027-03-31
```

An organisation's limit, placed high in the tree and tried out first:

```yaml
kind: NetworkPolicy
name: outside-limit
spec:
  deny:
    - to: outside
      except:
        - {from: {namespace: /shop}, to: {host: "*.stripe.com"}}
        - {from: {namespace: /platform/mail}}
      mode: report
      why: only reviewed destinations
```

## 4. Fields

All changes happen in place. No program restarts.

| Field | Meaning | Default |
|---|---|---|
| `mode.inside` | `enforce` or `report` for missing permissions between workloads | `enforce` |
| `mode.outside` | the same for destinations outside | `enforce`; `report` in `dev` |
| `allow[].from`, `.to` | one end must be a workload of this namespace | required |
| `allow[].port`, `.protocol` | one port or a range | required; `tcp` |
| `allow[].until` | the rule ends on this date; the plan warns 14 days before | none |
| `deny[].from`, `.to`, `.port` | applies to this namespace and everything below | any |
| `deny[].except` | exceptions, written only by the owner of the deny | none |
| `deny[].mode` | `enforce` or `report` | `enforce` |
| `why` | reason, shown when a connection is refused | required |

- **Ends** are `Kind/name`, `{namespace: /path}`, `{host: name}`, `{addresses: […]}`, `outside`, or `any` for every workload of the installation. There are no label selectors. A namespace is stored by its permanent ID. To reach a workload in another namespace, use `uses` and a grant, not `allow`.
- **Down the tree:** `deny` is a guardrail, so children can only add to it. `mode` is a default, so the nearest wins. At most one policy per namespace sets `mode`.
- **`report` relaxes only "no permission found".** Denies and the blocks in section 6 still apply.
- **A `host` is refused in a plain `deny`**, because we cannot know every address behind a name. It works in `allow` and in `except`.
- A leading `*.` matches one or more labels. The plan warns about names under which anyone can rent a host, such as `*.amazonaws.com`.

## 5. Classes

There is no `class` field. Each end is checked where it runs, so the guarantee follows the class of the two workloads. The plan states the result for every pair and fails when a `deny` cannot be enforced there.

| Where | Enforced by | Guarantee | Footprint and limits |
|---|---|---|---|
| **dev** | nftables on the one machine | per workload; outside is reported only | part of the node agent |
| **Own nodes, production** | nftables on both nodes, WireGuard between them | per workload, both ends; survives `machine`; keeps working without the control plane | estimate: 10–20 MiB of kernel memory per node with 110 copies; WireGuard adds 60 bytes per packet on IPv4, 80 on IPv6 |
| **AWS**: ECS, RDS, ElastiCache | one security group per workload, one rule per pair on each side | per workload, by group reference | 60 rules per direction and group, 5 groups per interface, their product at most 1,000 ([quotas](https://docs.aws.amazon.com/vpc/latest/userguide/amazon-vpc-limits.html)) |
| **Google**: Cloud Run, Cloud SQL | outgoing: VPC firewall by service account; incoming to Cloud Run: IAM invoker | outgoing per workload; incoming by identity, HTTP only | firewall logging is not available for Cloud Run ([docs](https://docs.cloud.google.com/run/docs/configuring/vpc-direct-vpc)) |
| **Azure**: Container Apps, databases | network security group on the subnet | per environment, not per workload | one environment per group of workloads that must be separated |

**What clouds cannot express**
- **Names.** Security groups know addresses and groups only. An outside `host` for an ECS workload needs a proxy or firewall product, or the plan fails. Google's firewall accepts names for virtual machines; whether that covers Cloud Run is unverified.
- **Denies.** Security groups only allow. We leave out the matching rules and remove the default "allow all outgoing".
- **Cutting live connections.** AWS lets tracked connections continue after a rule is gone ([docs](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/security-group-connection-tracking.html)). The plan says so.
- **The caller's identity at a managed database.** Cloud SQL authorises private (RFC 1918) addresses automatically ([docs](https://docs.cloud.google.com/sql/docs/postgres/configure-private-services-access)). RDS sees our node, not the workload. Then only the sending side checks the workload, and the database login is the second lock.
- **Data leaving through a cloud API.** Allowing `storage.googleapis.com` allows everybody's buckets. Only a service perimeter stops that. It judges API calls and projects, not connections, so it stays a concrete cloud resource. The plan warns when such a name is allowed without one.

## 6. How it works on our own nodes

### Identity is the basis, addresses only carry it
`Identity` gives each workload a permanent number. A node holds a map from address to number, only for the peers of its own copies. Estimate: 22,000 entries and about 3 MiB for 110 copies with ten peers of 20 copies each.

| Carrier | Cost | Decision |
|---|---|---|
| Address map per node | a little memory; can be out of date | **used everywhere** |
| WireGuard between nodes | larger packets, CPU for encryption (no trustworthy figure found; to be measured) | **always on** in the first version, in clouds too ([`node-network.md`](node-network.md)). Switching it off comes only after measurements |
| mTLS through a proxy | Istio states 0.06 vCPU and 12 MB per 1,000 requests/s for its node proxy, 0.20 and 60 MB for a sidecar ([docs](https://istio.io/latest/docs/ops/deployment/performance-and-scalability/)) | not required; programs can use certificates from `Identity` |

- **Both ends check.** A node knows its own copies for certain, because it started them, and looks up only the far end. So one cut-off node with an old map cannot open a wrong path alone.
- **WireGuard ties addresses to nodes.** It drops a packet whose source is not in that node's range ([cryptokey routing](https://www.wireguard.com/)). The map comes from the cell, so a node that was taken over can only pose as workloads placed on it.
- **Addresses rest for at least 10 minutes** before reuse, oldest first.
- **Outside traffic has no identity**, only an address, after any NAT. The recommended way in is a `Route`, whose gateway has an identity.

### The first milliseconds of a copy
1. The placement brings the copy's rules. The cell publishes the new address at the same moment, before the image is pulled.
2. The agent loads the rules in one kernel transaction, then connects the interface, then starts the program.
3. A far node that does not know the address yet drops the first packet silently and asks the cell. TCP tries again after about a second.

So the failure is a delay, never an open door.

### Restart, upgrade and lost control plane
- Rules live in the kernel and on the node's disk. A dead agent or control plane changes nothing, and a reboot loads the last rules.
- A starting agent reads the kernel first and applies only differences. It removes nothing until it has a complete list.
- An upgrade builds a second table and swaps it in one transaction. We touch only our own table.
- On tightening, connections that are no longer allowed are cut. The plan shows how many are open.
- The later eBPF datapath uses the same rule data and runs in comparison mode before it takes over from nftables.

### Outside names
The node's resolver adds the returned addresses to the copy's allowed set before it releases the answer. Addresses stay for one hour after the last answer, or as long as a connection uses them, up to 256 per name. The agent removes them, never a kernel timer, so a dead agent cannot close a working path. Two resolver processes share the port, so one can be upgraded.

**What a name rule guarantees:** the program reaches only addresses that an allowed name resolved to, on the allowed port. **What it does not:**
- A shared address, for example at a CDN, also opens every other name behind it.
- Someone who controls an allowed name's DNS controls where it leads.
- A hard-coded address is refused, and the refusal says that no name was looked up.

With `outside: enforce` the resolver also refuses names that are not allowed. This stops data smuggling through DNS queries, except below an allowed name that the attacker controls.

### The node and cloud metadata
These blocks hold in every mode, no `allow` opens them, and only the four open paths are exempt:
- All link-local addresses, plus `fd00:ec2::254`, `fd20:ce::254` and Azure's `168.63.129.16`. Cloud credentials come from `Identity` instead. Cloud nodes also require IMDSv2 with a hop limit of 1.
- The node itself.
- Packets with a foreign source address. They are dropped **before** connection tracking.

Copies on the node's own network have no address of their own. They need a grant, are matched by cgroup when sending, and are marked "weaker" in the plan. A change to the node's firewall reverts by itself if the node cannot reach its cell within 60 seconds.

### From observation to Git
1. Nodes count pairs: from, to, name looked up, port, verdict. Sums go to `Telemetry`, never to the core's log.
2. `propose` opens a pull request that adds `uses` entries to the calling workloads, each with count, first and last seen. Addresses without a name are listed as unexplained and never become rules.
3. `enforce` is offered when 14 days are covered by all nodes, the unexplained list is empty, and every scheduled `Job` has run inside the window. Otherwise the plan names the gaps. Missing reports are not "no traffic".
4. Every tightening goes to one node, then 10%, then all. If a pair that worked during reporting is refused, it stops and goes back.

New namespaces enforce from day one. Imported and adopted ones start with `report` in both modes, written in a visible file. The plan of every later change is checked against 30 days of observed pairs: "would refuse `Job/month-close` → `Service/ledger:8080`, last seen 30 November". This part is marked estimated.

## 7. Operations

No operation loses data. Removing a limit from the root repository adds trust and needs its signature; anywhere else the plan lists the pairs that become possible.

| Day | Operation | What it does | Effect |
|---|---|---|---|
| 1 | `propose` | turns observed traffic into a pull request | changes the spec, after merge |
| 1 | `enforce`, `report` | switches the mode, in steps | changes the spec |
| 1 | `import` | translates Kubernetes policies; labels become names; lists what does not fit | changes the spec, after merge |
| 2 | `explain` | answers "why was this refused?" | only status |
| 2 | `probe` | opens one real connection from inside a copy | only status |
| 2 | `allow-for` | opens a pair for at most 24 hours; cannot pass a deny | expiring claim |
| 2 | `isolate` | cuts a suspicious workload off, sessions stay possible | expiring claim |
| 2 | `cut-now` | puts one deny everywhere at once, without steps | changes the spec; recorded as an override that becomes a pull request |
| 3 | `access-report` | lists who could reach what on a given date | only status |

A refused program gets an ICMP "prohibited" message at once. Linux then fails `connect()` immediately with "no route to host" ([`icmp.c`](https://github.com/torvalds/linux/blob/v6.12/net/ipv4/icmp.c), [`tcp_ipv4.c`](https://github.com/torvalds/linux/blob/v6.12/net/ipv4/tcp_ipv4.c)), which differs from "connection refused" by a program that is not listening. Packets from outside are dropped silently.

```
$ kermanich explain Service/checkout Service/payments:8080
REFUSED by the sending node n-17: no permission.
  Service/checkout has no `uses` entry for Service/payments.
  214 refusals since 14:02, last 14:09:31. Rules on n-17 are current.
  Receiving side accepts: Service/refunds, Route/api.
Fix: targets/prod-eu/checkout.yaml, spec.uses:
  - {ref: Service/payments, as: PAYMENTS}
```

For a deny it names the policy, its file, commit and `why`. If nothing was refused, it says so and checks the rest: nothing listens, the name does not resolve, a cloud rule or connection limit is in the way. One refusal per pair and minute becomes an event on the workload; the rest are counted.

## 8. Swapping the class

Live. When a workload or database moves between our nodes and a cloud, new rules are opened first, traffic moves, then old rules are closed. The plan shows each pair whose guarantee gets weaker, for example "`Postgres/orders` now accepts every node of the cell; the workload check remains on the sending side".

## 9. When things fail

| Failure | What happens |
|---|---|
| Agent dead | all rules hold; changes wait; status shows the node as behind |
| One resolver process dead | the other one answers |
| Both dead | existing connections and known addresses work; new lookups fail |
| Control plane or Git down | no changes; everything running continues, without time limit |
| Node cut off | old map; the other end still checks with current rules |
| Kernel rejects new rules | the old ones stay; status says "n-17 has 41, wants 42"; no new copies start there |
| Connection table full | new connections fail; one copy may use at most half of the table; alert at 80%; `explain` names it |
| Policy file unreadable | last rules hold |
| Cloud quota reached | the plan fails before anything changes |

Status always says on how many nodes and cloud resources a policy is in force.

## 10. What operating this has taught others

Public post-mortems about network policies are rare. I found no first-hand report of a default-deny rollout that broke DNS, only guides that warn about it.

| What happened | Source | What it changed here |
|---|---|---|
| **Policies are ignored silently.** Without a supporting plugin a Kubernetes policy "will have no effect". On EKS it does not cover Fargate or Windows nodes. A status field was tried and withdrawn in January 2023 | [Kubernetes](https://kubernetes.io/docs/concepts/services-networking/network-policies/), [EKS](https://docs.aws.amazon.com/eks/latest/userguide/cni-network-policy.html), [KEP-2943](https://github.com/kubernetes/enhancements/tree/master/keps/sig-network/2943-networkpolicy-status) | status per node; the plan fails where a deny cannot be enforced |
| **New pods start open.** On EKS pods begin with "allow all" until policies arrive, typically 1–3 s according to the maintainers. Strict mode closes the gap, but users reported slower starts | [EKS](https://docs.aws.amazon.com/eks/latest/userguide/cni-network-policy-configure.html), [issue 271](https://github.com/aws/aws-network-policy-agent/issues/271) | rules travel with the placement and load before the program starts |
| **Pods lost their identity.** On GKE 1.33–1.35 a race deleted the identity records of running pods, so their traffic was dropped. On 1.32 new pods hung waiting for one | [GKE known issues](https://docs.cloud.google.com/kubernetes-engine/networking/docs/known-issues) | identity is part of the placement, not a separate object with its own cleanup |
| **Identities ran into a limit.** Cilium makes one per set of labels and has 65,535 per cluster; unique labels multiply them | [Cilium](https://docs.cilium.io/en/latest/operations/performance/scalability/identity-relevant-labels/), [ranges](https://github.com/cilium/cilium/blob/c654121f77d16598b823da51910ba7219ab9a1de/Documentation/internals/security-identities.rst) | one permanent number per workload; no selection by labels |
| **Monzo prepared isolation for 1,500 services** with 9,300 connections. Rules came from scanning code and lived with the *caller*. Blocked traffic was only logged, for a month, to find rare paths. Dropping was still off when they published | [Monzo](https://monzo.com/blog/we-built-network-isolation-for-1-500-services) | `uses` sits next to the caller's code; the target's owner holds the grant; observation must cover rare jobs |
| **VK rejected rules generated from traffic**: they missed paths, were bulky, and used "world" where it did not belong | [VK, in Russian](https://habr.com/ru/articles/743512) | `propose` writes names, a person merges, unexplained addresses never become rules |
| **DNS rules depend on a user-space process.** In Cilium DNS for such policies depends on the agent, and the separate proxy is still alpha. GKE refuses new connections once the DNS record's lifetime ends, and says shared addresses open other domains | [Cilium](https://docs.cilium.io/en/latest/security/standalone-dns-proxy/), [GKE](https://docs.cloud.google.com/kubernetes-engine/docs/how-to/fqdn-network-policies) | two resolver processes, one hour of grace, no kernel timers, an honest guarantee |
| **An invisible connection table filled up.** At Datadog clients kept calling addresses of deleted pods, about 90,000 attempts in 90 s on one address. The cloud's table overflowed while the node's looked fine | [Datadog](https://www.datadoghq.com/blog/engineering/grpc-dns-and-load-balancing-incident/) | retired addresses answer "unreachable" at once; a limit per copy; `explain` reads the cloud's counter |
| **A neighbour poisoned the shared connection table.** Crafted raw packets from a pod on the same node bypassed policies on EKS, as Red Hat describes it | [CVE-2026-122266](https://access.redhat.com/security/cve/CVE-2026-122266) | source check before connection tracking; raw sockets off by default |
| **Metadata services gave credentials away.** On AKS a plain pod could read node secrets from `168.63.129.16` (2024, since fixed). In the Capital One breach a firewall was tricked into fetching credentials, according to an unnamed source; AWS disputes that its services were the cause | [Mandiant](https://cloud.google.com/blog/topics/threat-intelligence/escalating-privileges-azure-kubernetes-services), [Krebs](https://krebsonsecurity.com/2019/08/what-we-can-learn-from-the-capital-one-hack/) (second-hand) | blocked in every mode, including the less known Azure address |
| **A global policy change took Google Cloud down** on 12 June 2025. A policy with blank fields was replicated worldwide within seconds and crashed its readers | [Google](https://status.cloud.google.com/incidents/ow5i3PPK96RduMcb1SsW) | organisation-wide denies also go in steps; blank fields are refused before commit; a node keeps its last good rules |
| **Google's perimeters have a dry run** that logs only what is allowed today and would be denied | [VPC Service Controls](https://docs.cloud.google.com/vpc-service-controls/docs/dry-run-mode) | the same meaning for `deny[].mode: report` |

## 11. Prior art read

| Gap in Kubernetes NetworkPolicy | Kubernetes `ClusterNetworkPolicy`, Cilium | Here |
|---|---|---|
| open by default | a baseline level can close it; Cilium has enforcement modes | closed |
| no deny | Accept, Deny and Pass, two tiers, priorities 0–1000; equal priorities give an undefined result | deny always wins, no priorities |
| no names | `domainNames`, experimental and only for Accept; Cilium has it | `host`, only where a miss is safe |
| no logging, no reason | Cilium logs verdicts and drops silently by default | refusal with a reason, `explain` |
| labels | labels | names and namespace paths |

`ClusterNetworkPolicy` replaced AdminNetworkPolicy and its baseline variant. It reached v1beta1 in [v0.3.0](https://github.com/kubernetes-sigs/network-policy-api/releases/tag/v0.3.0) on 6 November 2026.

| Source | Taken | Different |
|---|---|---|
| kubernetes `1218fe6`, `pkg/proxy/nftables/README.md`, `proxier.go:1780` | own table; policy is checked after the service address is resolved; before kernel 6.2 an unused chain cannot be deleted at once | we need Linux 6.12 anyway |
| enhancements `c8f520d`, KEP-3866, KEP-2091 | one atomic transaction; the case for admin denies | no Pass action |
| network-policy-api `e9161c7`, `apis/v1beta1/clusternetworkpolicy_types.go`, `npeps/npep-133` | an unknown field fails closed; no deny by name; trust only our own resolver | the resolver also limits questions; NPEP-133 does not |
| cilium `c654121`, `Documentation/security/threat-model.rst`, `policy-creation.rst` | audit mode | theirs switches off all enforcement on a node, and its per-pod setting is lost on restart; ours is a field in Git |
| cilium [issue 31979](https://github.com/cilium/cilium/issues/31979) | after a restart, WireGuard peers were rebuilt from nothing and traffic broke | read the kernel first, remove last |
| [Cilium design note](https://hackmd.io/@youngnick/SJFj0UZha) on stale identities | a cut-off node plus a reused address gives a wrong identity | check on both ends, let addresses rest |
| terraform-provider-aws `2e4ba70`, `internal/service/ec2/vpc_security_group.go:223,497` | remove the default outgoing rule; remove rules before groups that refer to each other | – |

## 12. Hardest problems and cost

1. **Closed outside access annoys people first.** The only cure is a refusal that contains the fix.
2. **Rare traffic.** 14 days do not show a yearly task. We can list jobs that did not run, but not rare code paths.
3. **Names.** Shared addresses cannot be told apart below TLS. Checking the TLS server name needs a proxy and stops working once that name is encrypted. Not in the first version.
4. **Popular targets.** A service used by every copy needs a very large address set and an update for each new copy. Such a target can write `allow: {from: any}`, which is checked by address range and needs no set. It gives up telling callers apart.
5. **Two backends** must give identical answers, proven by one shared test suite.
6. **Breadth.** Filtering packets is the smaller part. Observation, `explain`, the resolver and one mapping per cloud are the larger one.

## 13. Needs from others

- **`Pod`**: `{host, port}` in `uses`; raw sockets off by default; host network only with a grant; declared ports with protocol.
- **`Identity`**: a permanent number per workload that is never reused; cloud credentials without metadata addresses; an identity for each `Route` gateway.
- **`Service`**: picks the target copy before the check; keeps the address of a removed copy retired for 10 minutes.
- **`Domain`**: the node resolver, two processes, which waits for the rule before it answers.
- **`Telemetry`**: 30 days of pair sums; collection on the node, so that collectors need no permission.
- **`Job`**: schedule and last run readable.
- **Data resources**: their own connections, such as backups to a `Bucket`, declared as `uses`.
- **Core**: an index that tells which nodes need which permission; rules delivered with the placement; grants on the target resource.

## 14. Open questions

1. **Nobody owns the network of the copies:** addresses, encryption between nodes, the resolver, the node's firewall. `Service`, `Domain`, `Identity` and this design depend on it. *Recommended:* one design for the node network, owned by the node agent, not a base resource.
2. **May `uses` name an outside host?** Without it, every program that calls an outside API needs a written policy. *Recommended:* yes.
3. **Is this a base resource at all?** It has no class, and cloud versions differ in strength, not only in implementation. *Recommended:* keep it in the list, but treat it as settings attached to a namespace.
4. **Put the workload number into IPv6 addresses?** The far node could then read the identity from the address, without a map or delay. Fly.io puts an organisation number into its addresses ([source](https://fly.io/blog/incoming-6pn-private-networks/)). Many programs listen only on IPv4, so the map stays. *Recommended:* reserve the address layout now, use it with eBPF.
5. **Tightening goes in steps**, while IDEA section 6 says removing rights is immediate. That rule is about trust in people; a network deny can stop production. *Recommended:* steps by default, `cut-now` for emergencies.
