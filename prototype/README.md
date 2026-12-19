# Throwaway prototype

Build with `cargo build --release`. Built to test the assumptions in `../IDEA.md`. Conclusions are in `../LESSONS.md`, raw output in `RESULTS.md`. Do not build on this code.

| Command | Tests | Needs |
|---|---|---|
| `proto core [seeds]` | creating and deleting in a hostile simulated cloud | nothing |
| `proto rollout [seeds]` | version rollouts with bad versions and crashes | nothing |
| `proto git <new folder>` | sync, takeover, state wave, rollout over 12 installations | `git` |
| `proto scale <folder> [n]`, `proto reopen <file>` | memory and storage for many resources | nothing |
| `proto types <schemas> <forcenew.jsonl> <stateful.json>` | planning from AWS type models | see below |
| `proto helm <folder>` | translating rendered charts | `helm template` output named `<chart>.1.yaml` |

`run_all.sh <inputs> <new folder>` runs everything.

**Inputs, not stored here:** the AWS CloudFormation schema package (1,957 files), the Terraform AWS provider at commit `2e4ba701d503`, cfn-lint's `StatefulResources.json`, and rendered Helm charts. `tools/forcenew` and `tools/waiters` read provider source as data and never run it.

Git experiments use local repositories only, ignore your Git settings and do not sign commits. `haiku-output/` is under MPL-2.0, see its notice.

**Prior art read:** Kubernetes `1218fe6f2048` (`deployment/rolling.go`, `garbagecollector.go`), OpenTofu `1e91994b9e08` (`plans/objchange/compatible.go`), Config Connector `c49d1c6776b2` (`lease/leaser/leaser.go`), Terraform AWS provider `2e4ba701d503`. No code was copied.
