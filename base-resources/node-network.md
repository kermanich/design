# Node network

Status: design, 2026-12-19. Nothing here was tested. Numbers marked *(estimate)* are ours.

## 1. What it is

The network between copies: their addresses, the encrypted path between nodes, the virtual addresses of services, the names, the way out, and the firewall of the host. It is part of the node agent, and there is one per cell.

Its settings are one object per cell, **`NodeNetwork`**, in the root repository. Most installations never change it after the first day.

| This design owns | Others own |
|---|---|
| addresses and who has them | which copies exist ([`Service`](service.md), [`StatefulService`](stateful-service.md)) |
| the path, encryption, packet size | who may connect ([`NetworkPolicy`](network-policy.md)) |
| running the resolver and Envoy | names and answers ([`Domain`](domain.md)); splits and balancing rules (`Service`) |
| the host's firewall | traffic from outside ([`Route`](route.md) and its `Entry`) |

**It is not** a plugin interface. There is no CNI, and no other product can be put in its place.

## 2. Contract

- Every copy has its own IPv4 and IPv6 address and reaches every other copy of the cell directly, if `NetworkPolicy` allows it. Between copies there is no address translation that hides the sender.
- TCP, UDP, SCTP and ICMP. No multicast or broadcast between copies.
- Everything between nodes is encrypted with [WireGuard](https://www.wireguard.com/protocol/), in the kernel.
- Nodes need to reach each other on one UDP port, over IPv4 or IPv6. They may be in different networks, sites or clouds.

**Ports** (no service is registered for them at [IANA](https://www.iana.org/assignments/service-names-port-numbers/service-names-port-numbers.xhtml)):

| Port | Where | For |
|---|---|---|
| 14600/udp | every node | WireGuard |
| 14601/udp | every node | WireGuard, second key during a change |
| 14610/tcp | core members | nodes and their core |
| 14611/tcp | core members, from each other only | the store |
| 14620/tcp | inside the tunnel only | node to node: readiness, neighbours, images |

## 3. Example

Nothing has to be written. The installer asks one question, "does your company use 100.64.0.0/10?", and writes this:

```yaml
kind: NodeNetwork
name: cell-1
spec:
  copies: [100.64.0.0/11]
  lasting: 100.104.0.0/13
  virtual: 100.112.0.0/14
  ipv6: fd5e:91c4:7a20::/48        # random, the same for all cells of the installation
```

With a fixed sender address for a partner that only admits known addresses:

```yaml
spec:
  exits:
    partners:
      addresses: [203.0.113.10, 203.0.113.11]
      nodes: {groups: [edge]}
      namespaces: [/finance]
---
kind: Service
name: export
spec:
  uses:
    - {host: sftp.partner.example, port: 22, via: exit/partners}
```

## 4. Fields

| Field | Meaning | Default | A change |
|---|---|---|---|
| `copies` | IPv4 blocks for copies. Each node gets a /24 from them | `100.64.0.0/11`, room for 8,192 node ranges | **blocks can be added**; one can be removed when empty |
| `lasting` | addresses that follow a copy of a `StatefulService` | `100.104.0.0/13` | add only |
| `virtual` | addresses of services | `100.112.0.0/14` | add only |
| `ipv6` | a random private /48 ([RFC 4193](https://datatracker.ietf.org/doc/html/rfc4193)) | generated | refused |
| `mtu` | largest packet of a copy | smallest node interface minus 80, at least 1280 | in steps (section 6) |
| `upstreamDns` | the site's resolvers | from the first node | in place |
| `exits` | named ways out with fixed addresses | none | in place |
| `adminNetworks` | who may reach SSH on nodes | any, shown as a warning | in place, undone if it locks us out |
| `datapath` | `nftables`, later `ebpf` | `nftables` | in waves |

Encryption has no switch in the first version (question 1).

## 5. Classes

| Class | Implementation | Promises |
|---|---|---|
| `dev` | one machine: same tables, names and virtual addresses. No WireGuard and no open port | `survives: process` |
| Own nodes, `production` | this design | a lost node takes only its own copies along |
| Nodes in AWS, Google, Azure | the same. The cloud's network only carries the WireGuard packets | same |
| Fargate, Cloud Run, Container Apps | none of this; the cloud's network. Links are described by `Service` and `NetworkPolicy` | – |

**Why the same network inside clouds.** Giving each copy an address of the cloud's own network is faster, but runs out of addresses and slots (section 10) and needs a different design in each cloud. Our addresses cost the cloud nothing. **The price:** a cloud firewall or database sees the node, not the copy, and encryption takes CPU even where the cloud already encrypts.

**Footprint** *(estimates)*: kernel rules, WireGuard peers and maps 20–40 MiB per node, resolver 2 × 10 MiB, Envoy 60 MiB where needed. No extra process for the datapath: it is in the kernel and the agent.

## 6. How it works on our own nodes

### Addresses

| Range | Given to | Lives as long as |
|---|---|---|
| `copies`, a /24 per node | `Service`, `Job`, `NodeService` copies | the copy on this node, restarts and reboots included |
| `lasting` | copies of a `StatefulService` | the copy's number, on whatever node it runs |
| `virtual` | services, and the writer or leader addresses of data resources | the object |
| node address, first in its /24 | the agent | the node |

- **A node needs nobody to hand out an address** from its own range. With 110 slots, 254 addresses leave room for addresses that must rest 10 minutes. If a node runs out, it gets a second /24. Nothing waits for a cloud API.
- **A lasting address is one entry in the tunnel table of the node that holds the copy.** Moving it to another node takes it from the first one in the same step, because WireGuard allows an address to one peer only (`allowedips.c:199`). It moves only after the cut-off is proven.
- **IPv4 addresses are unique in a cell, IPv6 in the installation.** Two cells may use the same IPv4 blocks.
- **IPv6 layout**, fixed now and used fully by eBPF later: 48 bits installation, 8 cell, 16 node, 32 workload number, 24 copy. The reserved node numbers `fffe` and `ffff` mean lasting and virtual. The workload number in the address answers question 4 of `network-policy.md`.
- **Names answer with IPv4 only** at first, because many programs listen only there. A port with `ipv6: true` also gets an IPv6 answer.

**Overlap with the customer's networks.** 100.64.0.0/10 is meant for carriers, so companies rarely use it, and AWS suggests it for pods. But it is not free everywhere: Tailscale uses it, and its Linux client [drops foreign traffic from that range](https://tailscale.com/docs/reference/troubleshooting/network-configuration/cgnat-conflicts). Therefore:
1. `doctor` and every joining node compare our blocks with the host's routes, interfaces and firewall rules. An overlap **refuses the join** and names the route.
2. The defaults leave out 100.96.0.0/13, because Alibaba's metadata service sits at 100.100.100.200.
3. Blocks are a list from the first day. Kubernetes has one range per cluster that cannot grow, and the proposal to change that was withdrawn (KEP-2593).

### The path between nodes

```
copy ── veth ── rules of this node ── WireGuard ══ UDP 14600 ══ WireGuard ── rules ── veth ── copy
```

- Each node has one WireGuard interface and one peer per other node of its cell. The peer list is complete, about 1 MB for 5,000 nodes *(estimate)*, so no first packet waits for a lookup. Silent peers cost no traffic.
- A packet is accepted only if its sender address belongs to the node whose key encrypted it. That is the base of the rules on the receiving side.
- Copies are connected with fixed neighbour entries. There is no ARP between them, so no neighbour table can overflow.
- **Node-to-core traffic does not use the tunnel.** It needs no peers to work, so a broken network can still be repaired. The tunnel, in turn, works without the core.

**Keys**
1. The agent makes the WireGuard key when the node joins and seals it with the TPM, or keeps it in a file where there is none. The kernel needs the plain key in memory.
2. It sends the public key over the connection proven by its node key. The core adds it to the peer list. No other way leads into that list.
3. The key stays the same over reboots, so a node can return while the core is down.
4. WireGuard changes its session keys every two minutes by itself. We replace the lasting key only on demand (`replace-key`): a second interface on 14601, all peers learn it, traffic moves, the first one goes.
5. A revoked node disappears from all peer lists within seconds *(estimate)*. A node that is cut off from the core keeps the old list. Both ends check, so it can only reach peers that are cut off too.

**A node's address may change.** WireGuard remembers where a peer was last heard from. Nodes behind NAT send a keep-alive every 25 s, and two nodes behind different NATs need one open port on one side. We build no relay in the first version.

**The clock matters.** WireGuard refuses a handshake whose time is older than the last one it saw from that peer. A machine without a clock battery would be locked out by its own past. So the agent never starts with a time earlier than the last one saved. It reaches the site's time servers outside the tunnel.

**Between cells.** A cell never knows another cell's nodes. Two or more *link* nodes per cell hold tunnels to the link nodes of the others, over IPv6. A service in another cell gets a virtual address in the caller's own cell, which leads to the links, and the cell that owns it picks the copy there. This comes after the first version.

### Packet size
A wrong size is the worst kind of fault: small requests work and large ones hang.

- **Copies get the underlay's size minus 80 bytes**, the WireGuard overhead with IPv6 outside: 1420 on normal Ethernet, 1380 in Google's default network (1460), 8921 in an AWS network with large frames.
- **The size is one stored number per cell. It is never computed from an interface that we made.** GKE did that, and the size shrank by 80 at every restart (section 10).
- **It is tested, not believed.** A joining node sends full-size packets that may not be split to three neighbours. Every pair that exchanges traffic repeats this each hour, with a random offset. If full-size packets fail while small ones pass, the route to that peer gets the largest size that works, and an alarm names the pair.
- TCP is also told the right size at connection start, in both directions.
- "Packet too big" messages are always allowed, in our rules and in the cloud rules our engines write. This cannot be switched off.
- Lowering `mtu`: first the routes everywhere, then new copies. Raising: every node is tested first. Running copies keep theirs.
- Below 1360 on the underlay a node cannot join, since IPv6 needs 1280 inside.

### Virtual addresses: the kernel and Envoy

Every service with ports has one virtual address that does not change. No interface carries it. The caller's node translates it.

| Port protocol | Who picks the copy | How |
|---|---|---|
| `tcp`, `udp` | kernel | nftables picks from a weighted map per version, once per connection |
| `http`, `grpc` | Envoy on the caller's node | the kernel hands the connection to the local Envoy, which picks per request |
| `NodeService` address | kernel | always the local copy, otherwise refused |

- **Only services that programs here may call are present.** A call to any other virtual address is refused at once, with the reason for `explain`.
- **Envoy is a helper of the datapath, not the owner.** The agent writes its configuration through a local socket and keeps a copy on disk, so Envoy can restart while the agent is down. It runs without root, in its own memory branch, with one capability: sending with the caller's address. Whoever takes over this Envoy can act as every program on this node, but not on others.
- **If Envoy fails,** the agent sees it within a second and changes one map entry. The kernel then balances per connection until Envoy has been healthy for 30 s. `status` says that splits are less exact meanwhile. If the agent is down as well, HTTP calls fail until one of them is back.
- **A service with no copies** gets an immediate refusal, never silence. So does a retired copy address, for 10 minutes.

### Readiness and neighbours
One node-to-node protocol on port 14620 serves both questions. Each node keeps one connection to each node it sends to and gets one answer a second: which copies there are ready, stopping or gone. It also carries "confirm that you send nothing more to copy X", needed for stopping without errors.

Three missed answers mean "stop sending there", unless only the agent is down (section 9). Three neighbours of each node also tell the core whether they see it ([`node.md`](node.md)). None of this needs the core.

### How rules reach a node, and how they fail
1. The core works out one **network state** per node: peers, local copies, far copies with their workload numbers, services, permissions, names, exits. Only what its copies need, except the peer list.
2. It sends changes against a known revision, over the bulk connection. The placement of a copy already contains its rules.
3. The node writes the state to disk, checks it, then loads all of it in **one kernel transaction**.
4. It confirms the revision. A copy starts only when its rules are loaded.

| Fails | Then |
|---|---|
| State is empty, damaged or has unknown fields | the old rules stay; `status`: "n-17 has 41, wants 42" |
| Kernel refuses the transaction | same, and the node takes no new copies |
| Agent dies between disk and kernel | the new agent compares and finishes |
| Core is down | the last state stays, without limit |
| An unknown sender arrives | dropped silently, and the node asks the core once. With the core down it stays dropped |

**The kernel keeps others away from our rules.** Our nftables tables are created with the flags `owner` and `persist` (in Linux 6.12, [`nf_tables.h:181-188`](https://github.com/torvalds/linux/blob/v6.12/include/uapi/linux/netfilter/nf_tables.h)). Other programs cannot change them, and `flush ruleset`, which some distributions run when their firewall service restarts, skips them. They outlive the agent, and the next agent takes them over. They are unprotected only in between.

**Routes have no such protection.** The agent listens for changes and restores its routes within a second. It also re-reads everything each minute, since events can get lost. It marks its routes with its own protocol number and touches no others.

### The resolver
[`domain.md`](domain.md) decides the names. The node runs the resolver: two processes, at 169.254.53.1 and .2, the same on every node. Queries never leave the copy's node, are not translated, and are excluded from connection tracking.

- Internal names come from a table on disk. It holds the names that programs here may use.
- Other names go to `upstreamDns`, over TCP or with new random ports, from the node's address.
- Before it releases an answer for an allowed outside name, it adds the addresses to the rules and waits for the kernel.

### The way out
- Traffic to the outside leaves with the **node's address**. Source ports are chosen at random, which avoids a known race in the kernel.
- **Ports are counted.** One address allows about 64,000 connections to the same target. The node warns at 70%, and `explain` names the copy that uses most. A copy may hold at most half of the connection table, whose size is set to 32,768 entries per CPU and at least 262,144 *(estimate)*.
- **`exits`** give a fixed sender address. The caller's node sends the traffic through the tunnel to an exit node, which translates it. Two exit nodes share the addresses like an `Entry` with `l2` or `bgp`. Losing one cuts its open connections. In clouds an exit may be the cloud's NAT gateway.
- The connection is allowed only by `uses` or a policy. `via` adds no permission.

### The host's own firewall
A second table, also ours, protects the machine itself. The default is closed for incoming traffic.

| Open | From |
|---|---|
| 14600–14601/udp | anywhere; WireGuard answers only to known keys |
| SSH | `adminNetworks` |
| 14610/tcp, the API | any, on core members. Both need a known key or a login |
| 14611/tcp | other core members |
| ports of an `Entry` | as the `Entry` says |
| ICMP errors, ping, address assignment | as the protocols need |

- **Copies cannot reach the host**, except for the resolver, the log intake and the credential address.
- Services that listen only on the machine's loopback address stay there. We never route that range, which was the hole in CVE-2020-8558.
- **A change that locks us out undoes itself.** If the node cannot reach its core within 60 seconds after a change while it could before, the old table returns.
- Another firewall on the machine can still drop our packets, because in nftables every table may refuse. The join check finds such rules, for example Docker's closed forwarding, and refuses with their names.

### From nftables to eBPF
The agent talks to the datapath through one narrow interface:

```
load(state, revision)   → applied | refused(reason)     all or nothing
read()                  → what the kernel really has
counters(), events()    → pairs, refusals, fill levels
explain(packet)         → the rule that decides, and its source
```

- **The state contains meaning, not rules:** "workload 812 may reach 455 on tcp/8080", never a chain or a map. Both datapaths get the same bytes.
- **One test suite for both.** It sends real packets through both and compares verdict, chosen copy, sender address and refusal. Differences stop the release.
- **The change goes node by node.** First eBPF runs in comparison mode: it decides, nftables acts, and differences are counted. Then new connections go to eBPF, while old ones finish through the kernel's connection table.
- eBPF programs are written in C and loaded from Rust. Attachments are pinned links, which another program cannot replace by accident.

What eBPF is for: choosing the copy when a program connects, so nothing is translated per packet; the identity inside the IPv6 address; and the flow-preserving layer that `Route` wants. **Until one of these is needed, nftables is enough.**

## 7. Operations

None loses data.

| Day | Operation | Effect |
|---|---|---|
| 1 | `network check`: overlap, ports, packet size, foreign rules, clock, between all or chosen nodes | reads; sends test packets |
| 1 | add an address block | changes the spec |
| 2 | `explain`, `probe` | defined in `network-policy.md` |
| 2 | `capture`: packets of one copy for a limited time and size | session, recorded; needs its own right |
| 2 | `replace-key` of a node | acts |
| 2 | pin the datapath or packet size of one node | expiring claim |
| 2 | `reload`: build the node's rules anew from disk and swap them | acts |
| 3 | change `datapath` | changes the spec, in waves |
| 3 | retire an address block | changes the spec; copies move first |

## 8. Swapping the class

`nftables` to `ebpf` is live, in waves, as above. `dev` to production is a new installation with the same files. Moving a cell to another IPv4 block is slow but live: add the block, give nodes new ranges, replace copies under their limits, retire the old one. Lasting addresses change only when their copies restart, and the plan lists them.

## 9. When things fail

| Failure | What happens |
|---|---|
| Core down | all traffic, names, balancing and readiness continue, also after reboots. No new peers, services or permissions |
| Agent down | kernel rules, tunnel, resolver and Envoy continue. Readiness answers stop, but the kernel still answers a ping through the tunnel. So callers keep the last answer for 60 s, then test the copies by connecting to them |
| One node pair cannot talk, others can | callers avoid the copies there. The pair is named in `status`; the node is not lost |
| Underlay splits | each side goes on alone. The core treats the far side as [`node.md`](node.md) says |
| Full-size packets get lost | smaller size for that peer, with an alarm |
| Connection table full | new connections fail, old ones go on; alarm at 80% |
| Another program deletes our routes | restored within a second; repeated deletion raises an alarm with the program's name if known |
| Exit node lost | the second one takes the address over in about 4 s *(estimate)*; open connections break |
| Two nodes get the same range through a fault | the store refuses it: a range is a unique row |
| Address block used up | no new node joins; alarm at 80% |

## 10. What operating this has taught others

| What happened | Source | What it changed here |
|---|---|---|
| **The packet size shrank at every restart.** GKE's network agent read the size of the WireGuard interface it had made itself, took off 80 bytes, and did so again at each restart. Older pods kept the larger size, and their large packets vanished without a message. The user reports that Google support confirmed the bug | [user report, Oct 2026](https://discuss.google.dev/t/gke-anetd-mtu-shrinking-causing-critical-node-network-failure-dataplane-v2/408280) | one stored number; full-size tests every hour |
| **Containers with 1500 on a network with 1460.** It had worked by luck. A change in Google's network removed the tolerance, and Docker inside GKE lost packets and timed out | [Google, Sep 2021](https://status.cloud.google.com/incidents/QSirAFiyN5yMeeE6GNxq) | the plan refuses nested networks with a larger size; TCP is told the right one |
| **DNS took 5 seconds.** Two questions sent together from one socket raced in the kernel's connection tracking, and one packet was dropped | [#56903](https://github.com/kubernetes/kubernetes/issues/56903), KEP-1024 | the resolver is on the node, with no translation and no tracking |
| **Addresses ran out.** At Neon a clean-up job failed, the number of copies rose to about 8,000, and the subnets were empty although they had 12,000 addresses: nodes kept about 4,000 in reserve. The settings changed to free addresses caused a second outage three days later | [Neon, May 2025](https://neon.com/blog/aws-cni-lessons-from-a-production-outage) | no address from the cloud's network; a fixed range per node, so nothing is hoarded; blocks can be added |
| **Ports ran out.** GitLab's nodes could not pull images, because all ports of the NAT service were in use: 14 addresses, 917,504 ports. It took 60 minutes to notice, and 210 in all, because nobody measured it | [GitLab, Jan 2021](https://gitlab.com/gitlab-com/gl-infra/production/-/issues/3448) | ports are counted and warned about; images come from neighbours |
| **A systemd update deleted the rules.** A restarted service removed all routing rules it did not know. Datadog's pods lost their network in several regions and clouds | [Datadog, Mar 2023](https://www.datadoghq.com/blog/engineering/2023-03-08-deep-dive-into-platform-level-impact/) | owned tables; routes are watched and restored |
| **A firewall service clears everything.** On Arch Linux, `nftables.service` empties the whole rule set when it is reloaded or stopped, other programs' tables included | [bug 65220](https://bugs.archlinux.org/task/65220) | the `owner` and `persist` flags; a check at joining |
| **The trial did not contain the fault.** At Nebius a release merged two routes into one, so one withdrawal removed both. Pods in a region lost connectivity for up to 4.5 hours. It needed a sender updated before its receiver, which no trial node had, and rolling back repeated the fault in reverse | [Nebius, Mar 2025](https://nebius.com/blog/posts/incident-post-mortem-analysis-networking-issues-for-managed-services-for-kubernetes-march-13) | trials test old-to-new and new-to-old pairs, and going back too; state is complete, not a series of announcements |
| **Too many tunnel peers.** Fly.io's gateways held hundreds of thousands of dead peers. Loading them after a reboot was very slow, and some kernels crashed | [Fly.io](https://fly.io/blog/jit-wireguard-peers/) | peers are nodes, never copies; at most one cell's worth; removed when a node retires |
| **The tunnel would not come back after a reboot.** Devices could not reach a time server, so their handshakes were refused. The log said only "invalid handshake" | [WireGuard list, 2020](https://lists.zx2c4.com/pipermail/wireguard/2020-August/005788.html) | saved time; time servers outside the tunnel; `explain` names the clock |
| **Loopback was reachable from outside.** A kernel setting made by Kubernetes' node programs let neighbours reach services bound to 127.0.0.1 | [CVE-2020-8558](https://www.cve.org/CVERecord?id=CVE-2020-8558) | that range is never routed |

We found no public post-mortem in which WireGuard encryption between nodes ran out of CPU, and no trustworthy figure for its cost. Two often quoted reports, on overflowing neighbour tables and on port races, could not be opened and are not cited.

## 11. Prior art read

Kubernetes at `1218fe6f`, enhancements at `c8f520d6`, cilium at `c654121f`, aya at `886a7c8`, Linux at tag `v6.12`.

| Source | Take | Do differently |
|---|---|---|
| kubernetes `pkg/proxy/nftables/README.md` | own table; translate before routing; refuse unknown ports of a virtual address | refuse unknown virtual addresses too, instead of dropping; tables are locked |
| kubernetes `cmd/kube-controller-manager/app/core.go:74-77`, `nodeipam/ipam/range_allocator.go` | a /24 per node | several blocks, a second range per node |
| kubernetes `pkg/proxy/apis/config/v1alpha1/defaults.go:81-85` | 32,768 tracked connections per CPU | a share per copy |
| KEP-2593 (withdrawn), KEP-1880 | why one fixed range hurts | lists of blocks from the start |
| KEP-3866, KEP-6032 | nftables as the base; no node ports on loopback | no node ports at all |
| KEP-1024 | a resolver on each node | two processes, and no cluster resolver behind it |
| cilium `pkg/wireguard/agent/agent.go:415-515` | remove unknown peers only after every source has been read | one source, and removal only by explicit order |
| same, `:545` | refuse a key that another node uses | checked in the store |
| cilium `pkg/mtu/mtu.go`, `manager.go:23-70` | fall back to 1500 if nothing is detected; never go below 1280 | one size per cell, stored and tested. It reserves 95 bytes for WireGuard; we use the kernel's 80 |
| cilium `Documentation/security/network/encryption-wireguard.rst:264-289` | core nodes cannot depend on the tunnel they configure | node-to-core traffic is always outside, with its own TLS |
| Linux `drivers/net/wireguard/`: `allowedips.c:199`, `noise.c:497, 633-639`, `messages.h:45-48`, `device.c:280-297` | moving an address, the time rule, two minutes per session key, at most about a million peers, 80 bytes | – |
| Linux `net/netfilter/nf_tables_api.c:1336, 11595-11600`, `nft_flush()` | owned tables are skipped by a flush, survive their owner and can be taken over | – |
| aya `aya/src/programs/links.rs:234-341` | pinned links stay attached when the agent restarts | programs in C |

## 12. Hardest problems and cost

1. **Envoy with the caller's address.** Answers must return to Envoy and not to the program. That takes marks and extra routes, and is easy to get wrong together with the policy rules. Prototype it first.
2. **Faults between two nodes only.** They are rare, partial, and look like a broken program. Hence the tests per pair.
3. **Encryption cost** at 25 Gbit/s and more is unknown to us. Measure on the target machines before promising anything.
4. **Foreign hosts.** VPN clients, Docker and firewall tools change the same kernel settings. We detect more than we can prevent.
5. **Two datapaths** double the testing. The shared suite has to exist before the second one starts.

**Cost:** about 15,000 lines of Rust for addresses, peers, rules, readiness and checks, without the resolver. The eBPF datapath later is at least as much again, half of it C *(estimates)*.

## 13. Needs from others

- **`node.md`:** the node key and its connection, the local store, waves with neighbours in the baseline, saved time.
- **Core:** ranges as unique rows; the network state per node from an index; a change of one copy must not touch nodes that do not call it.
- **`Service`:** weights per version; which port is `ipv6`; one virtual address in every cell that calls the service.
- **`StatefulService`, `Volume`:** proof of the cut-off before a lasting address moves.
- **`NetworkPolicy`:** permissions as pairs of workload numbers; `via` is not a permission.
- **`Domain`:** the table of names per node.
- **`Pod`:** `NET_ADMIN` inside a Pod must not reach our tables. They are in the host's namespace, so this holds by construction, but it needs a test.
- **`Route`:** the same Envoy build; the ports of an `Entry`.
- **`NodeService`:** copies with `network: host` or `kernel: modify` can break all of this, so their plan must say it.
- **Cloud engines:** open 14600–14601/udp between nodes and allow "packet too big"; switch off the cloud's check of sender addresses only for exit nodes.

## 14. Open questions

1. **May encryption be switched off where the cloud already encrypts?** [`network-policy.md`](network-policy.md) says yes. It would need a second kind of path and a second proof of the sender. *Recommended: not in the first version. Measure the cost first.*
2. **Is 100.64.0.0/10 the right default?** It collides with Tailscale and some carriers, while 10.0.0.0/8 collides with most companies. *Recommended: yes, with the check at joining and a question in the installer.*
3. **IPv6 only inside?** It would remove ranges and overlaps. Too many programs listen only on IPv4. *Recommended: both, IPv4 in names, IPv6 between cells.*
4. **A relay for nodes that cannot reach each other?** Edge sites behind two NATs need it. *Recommended: no. Such a site should be its own cell.*
5. **Fixed sender addresses in `NodeNetwork` or as their own kind?** *Recommended: here, because only the platform team may hand out public addresses. Split later if teams need their own.*
