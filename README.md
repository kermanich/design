# kermanich design

What kermanich is, why it is built this way, and the evidence behind it. **Start with [`IDEA.md`](IDEA.md).**

*Kermanich* is Ukrainian for helmsman. It is one typed API for what a team runs: its own machines, the programs on them, and the cloud around them. Every change is planned before it happens, and losing data needs a person's signature. It is early work and not ready for production.

| Read | For |
|---|---|
| [`IDEA.md`](IDEA.md) | the whole system: rules, types, planning, rollouts, storage, scale, non-goals |
| [`base-resources/`](base-resources/README.md) | one design for each base resource, such as `Service`, `Postgres`, `Route` and `Volume`. Each lists what others learned from running it |
| [`research/`](research/) | sourced notes: public post-mortems, Kubernetes internals, Terraform, earlier attempts at one control plane |
| [`LESSONS.md`](LESSONS.md) | what a throwaway prototype proved, and what it proved wrong |
| [`CLAUDE.md`](CLAUDE.md) | rules for working on the code, including which licences may be read and ported |

## The rules that shape everything

1. Missing, empty or unreadable input never means delete.
2. Every controller can say what it would do, without doing it.
3. Observed state is the truth. Events only make things faster.
4. The intent is written down before every external call.
5. Only losing data and adding trust need a signed approval.
6. What already runs keeps running when the control plane or Git is down.

## Plan of work

The system is built in five steps, and each repository has a `spec<n>.md` for every step it takes part in: 1 the whole system, thin. 2 safe change. 3 AWS. 4 many machines. 5 production services without a cloud. Steps 1 to 4 are built; step 3 has only met a simulated AWS. Step 5 has not begun.

## Licence

Apache-2.0, see [`LICENSE`](LICENSE). The one exception is [`prototype/haiku-output/`](prototype/haiku-output/NOTICE.md): facts taken from the Terraform AWS provider, which stay under the [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/). Nothing in the product uses them.
