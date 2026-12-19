# kermanich design

- [`IDEA.md`](IDEA.md): what kermanich is and the decisions behind it
- [`base-resources/`](base-resources/README.md): one design per base resource, plus `Node` and the node network
- [`LESSONS.md`](LESSONS.md): what the throwaway prototype taught us
- [`research/`](research/): sourced notes
- [`CLAUDE.md`](CLAUDE.md): rules for working here

**The five builds:** 1 whole system, thin. 2 safe change. 3 AWS. 4 many machines. 5 production services without a cloud. Each repository has a `spec<n>.md` for every build it takes part in. The final test of each build is in `core`, for build 3 in `aws`.

Licence: Apache-2.0.
