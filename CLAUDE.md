# kermanich: how work is done here

`IDEA.md` is the agreed design. `LESSONS.md` is what the throwaway prototype taught us. `research/` holds the sourced notes behind both.

## Standing rule: check prior art at every stage
- Before specifying or changing a component, read how Kubernetes, OpenTofu or the relevant Terraform provider solved the same problem. Many details that look simple are already solved there, usually after an incident.
- Every `SPEC.md` has a "Prior art read" section, and every non-trivial change names what it was checked against: repository, file and commit, plus what we do differently and why.
- What may be read, ported or run:

| Source | Licence | Read | Port code from it | Ship or run in the product |
|---|---|---|---|---|
| Kubernetes, etcd, kcp | Apache-2.0 | yes | yes, with notices | no Kubernetes API in the product |
| OpenTofu, Terraform up to 1.5.7 | MPL-2.0 | yes | only into files that stay MPL-2.0 | no |
| Terraform providers, plugin SDKs, `tfplugin*.proto` | MPL-2.0 | yes | only into files that stay MPL-2.0 | no: test pipeline only |
| OpenBao | MPL-2.0 | yes | only into files that stay MPL-2.0 | yes: unmodified, as a separate program |
| Terraform core 1.6 and later | BUSL 1.1 | avoid; never put it in an agent's context when writing our code | no | no |
| Terraform Enterprise | closed, no public source | public docs only | no | no |
| `registry.terraform.io` | terms forbid scraping | no bulk download | no | no |

- Our own code is Apache-2.0. Anything derived from provider source stays MPL-2.0 in its own files, with upstream file and commit recorded. Whether AI-translated provider code counts as derived needs a lawyer before conversion grows past the pilot.

## Design rules that are easy to break
- Missing, empty or unreadable input never means delete.
- Events make things faster. Correctness comes from re-reading real state.
- Every controller has a side-effect-free plan.
- Nothing in the product depends on Terraform providers, CSI, CNI or a Kubernetes API.
- New code is Rust. eBPF programs that run in the kernel are C.
