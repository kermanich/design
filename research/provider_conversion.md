# Converting Terraform providers into loadable Rust controllers (state: 19 Dec 2026)

Labels: **[M]** measured by me on 2026-12-19 from shallow clones or downloaded files; **[E]** my estimate, inputs stated; **[I]** inference. SLOC = non-blank, non-comment lines. Nothing cloned was built or run.

Commits measured: [tf-aws 2e4ba70](https://github.com/hashicorp/terraform-provider-aws/tree/2e4ba701d5030e9bbf4d842475a86919164cf8b9) (12-18), [tf-google e0751db](https://github.com/hashicorp/terraform-provider-google/tree/e0751db135ccff7ab683477fd3885de283101818) (12-16), [google-beta 6c97771](https://github.com/hashicorp/terraform-provider-google-beta/tree/6c977719750c7282c340bf4eacc3e69e88c4e78e) (12-16), [azurerm 0c50f4d](https://github.com/hashicorp/terraform-provider-azurerm/tree/0c50f4d4a0b4231c782750824dd031a4905a6361) (12-18), [azapi 4dbc744](https://github.com/Azure/terraform-provider-azapi/tree/4dbc7447ec3b5dd389fdf2456c021609b88abe93) (12-16), [azuread b88c960](https://github.com/hashicorp/terraform-provider-azuread/tree/b88c9606f18c4d40ae139d53e1cd5a9b2d37b0ae) (12-15), [kubernetes ae29306](https://github.com/hashicorp/terraform-provider-kubernetes/tree/ae2930626adc9506773f72b43890b7902ee61211) (12-18), [cloudflare 0e040ec](https://github.com/cloudflare/terraform-provider-cloudflare/tree/0e040ec1e5f26a6b56da37802cb05bc3457ec65b) (12-10), [magic-modules da3b697](https://github.com/GoogleCloudPlatform/magic-modules/tree/da3b697774a6a0072dfa40b780817dce58165c07) (12-19), [Config Connector "KCC" c49d1c6](https://github.com/GoogleCloudPlatform/k8s-config-connector/tree/c49d1c6776b20a18236c21eaf40b48ae71096af9) (12-19).

## Ten most decision-relevant findings

1. **Google is running this experiment now, and it supports generating from API models, not translating provider code.** KCC's agent-driven factory grew direct (non-Terraform) controller files from 339 (1 Oct 2026) to 712 (19 Dec) [M]. In the same period, kinds defaulting to the Terraform controller only fell from 233 to 206, and DCL stayed at 65 [M]. Its tracker shows 10 of 213 legacy beta resources (4.7%) fully migrated ([status](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/dev/migration-tracker/MIGRATION_STATUS.md)).
2. **Behaviour parity is the cost, not typing code.** KCC's acceptance rule is a ready-made protocol: the old controller creates, the new one adopts, and it must issue **zero writes** ([migration testing](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/tests/README.MigrationTesting.md)).
3. **AWS size:** 1,769 resources, 690 data sources, 913K hand-written SLOC in services, 21,014 acceptance tests; median resource 249 SLOC, p90 731, max 3,806 [M].
4. **43% of AWS resource files contain no diff suppression, custom diff, waiter, retry or propagation timeout** [M]. They can be data for a generic engine. The 102 resources over 1,000 SLOC hold 26% of the code and need individual care.
5. **API models are rich enough for types and lifecycle skeletons.** CloudFormation publishes 1,957 types: 100% with `primaryIdentifier`, 88% with `createOnlyProperties`, 91% with create/read/delete/list handlers [M].
6. **One generic engine can serve thousands of types.** azapi covers 3,575 ARM types with 17K SLOC; azurerm uses 692K SLOC for about 1,113 resources [M].
7. **Tokens are not the constraint.** Scaling the published Bun port's token volumes to all AWS resource code costs about $2.4K at Haiku 5.5 prices, $37K on Sonnet 5.5 and $74K on Opus 5.5 [E]. Real-cloud verification and human review dominate.
8. **Haiku alone is the wrong tool.** Anthropic lists Haiku 5.5 for classification, extraction and routing, and recommends Sonnet/Opus 5.5 for complex agentic coding; Terminal-Bench 4.0 is 39.2% vs 70.6% for Sonnet 5.5 ([announcement](https://www.anthropic.com/claude-haiku-5-5)).
9. **Bridging is not free of fidelity bugs either.** Upjet, which bypasses Terraform Core, has an open bug where an async create can destroy and re-create a live resource ([#722](https://github.com/crossplane/upjet/issues/722)). The earlier "unmodified binary over tfplugin" design is safer, but the AWS binary is 814 MB unpacked [M].
10. **Upstream moves weekly.** The AWS provider had 52 releases in 2026, touching 508 distinct resources and adding 189 [M]. A one-off conversion is stale within weeks; the pipeline must be re-runnable per upstream change.

## Recommended pipeline and fallback

### Takeaway
Generate controllers from cloud API models into a typed resource IR; mine Terraform providers for behaviour as *data*; keep the unmodified provider bridge as day-one coverage, test oracle and permanent fallback. Promotion is per resource and reversible.

### Cited Findings
- Precedent for "model + overlay + small hooks": Magic Modules has 1,065 resource YAML files (median 164 lines), 70% with at least one custom hook, median 1 hook, p90 7 [M, [products](https://github.com/GoogleCloudPlatform/magic-modules/tree/da3b697774a6a0072dfa40b780817dce58165c07/mmv1/products)].
- AWS's ACK generates controllers from the API model plus `generator.yaml` and hook templates ([docs](https://aws-controllers-k8s.github.io/docs/contributing/code-generation/hooks)); in its RDS controller, hook/custom files are about 147 KB against 1.2 MB of resource Go [M via GitHub API].
- KCC's agent flow uses separate steps (types, identity/reference, mapper+fuzzer, mocks, controller, migration tests) with separate review agents ([tracker](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/dev/migration-tracker/MIGRATION_STATUS.md)).

### Inferences
Pipeline [I]:
1. **Schema capture (deterministic, no LLM).** Import CloudFormation + Smithy, Google protos/discovery + Magic Modules YAML, ARM TypeSpec/Bicep types, Kubernetes OpenAPI. Read Terraform schemas only for names, descriptions, sensitivity, defaults and import compatibility. Output: IR with field provenance.
2. **Behaviour capture (Haiku extracts, larger model adjudicates).** Output is a typed table, not Rust: waiter states/delays, retryable error code + message, replace conditions, normalizers, server-defaulted fields, pre/post steps, delete quirks. Each row cites file, line and commit. A Go AST scan cross-checks counts (for example every `ForceNew`), so omissions are detected mechanically.
3. **Code generation (deterministic).** The engine interprets or compiles the IR. Only residual logic becomes Rust hooks, written by Sonnet/Opus.
4. **Verification ladder.** L0 compile and schema conformance; L1 mapper round-trip fuzz; L2 replay of HTTP traces recorded from the original provider; L3 emulator; L4 real-cloud adopt-with-zero-writes; L5 shadow mode in production (native plans, bridge applies, differences logged).
5. **Upkeep.** Each upstream release yields changed resources → re-extract only those rows → re-run L0–L4.

Staged fallback per resource: **bridge → shadow → native → (on regression) bridge**. Generic Cloud Control/azapi-style CRUD covers types Terraform lacks. If conversion stalls, the product still works on the bridge.

### Gaps
- No public project was found that converts Terraform providers to Rust at scale.

## Size and shape of the providers

### Takeaway
AWS and Azure are the real hand-written mass. Google's and Cloudflare's providers are already generated, so their inputs should be used instead of their Go.

### Cited Findings
All [M] at the commits above.

| Provider | Resources / data sources | Hand-written non-test SLOC | Acceptance test functions | linux_amd64 zip / unpacked |
|---|---|---|---|---|
| aws 6.75.0 | 1,769 / 690 (+12 actions, 291 list, 11 ephemeral) | 913K in services, 958K total | 21,014 | 178 MB / 814 MB |
| google 8.12.0 | 1,030 + 468 IAM / 334 + 155 IAM | Go tree 1.55M, all emitted by Magic Modules | 6,712 | 42 / 141 MB |
| google-beta 8.12.0 | 1,081 + 489 IAM / 346 + 162 IAM | 1.62M, same source | 7,178 | 44 / 147 MB |
| azurerm 5.16.0 | ~1,113 / ~399 | 692K | 10,028 | 55 / 226 MB |
| azapi 2.14.0 | generic, 3,575 ARM types | 17K | 244 | 46 MB / not opened |
| azuread 3.10.0 | 58 / 21 (docs pages) | 35K | 383 | 16 / 61 MB |
| kubernetes 3.6.0 | 83 / 27 (docs pages) | 47K | 849 | 20 / 66 MB |
| cloudflare 5.30.0 | 292 / 502 (docs pages) | 347K, mostly Stainless output | 1,307 | 39 MB / not opened |

- AWS distribution: median 249, mean 377, p75 400, p90 731, p99 2,202. Largest: `aws_kinesis_firehose_delivery_stream` 3,806, `aws_instance` 3,549, `aws_ecs_service` 3,461, `aws_autoscaling_group` 3,357. 82% are under 500 SLOC, 94% under 1,000.
- AWS split: resource files 667K SLOC; helpers 98K (median 8 per service; QuickSight alone 35K, EC2 13K); data sources 87K; sweepers 30K. Hand-written tests 1.19M.
- azurerm: median 319, p90 750, max 7,328.
- SDK v2 vs Plugin Framework: AWS 1,234 / 535 (70/30). Google has 2 framework resources. azurerm registers 673 untyped + 440 typed resources, none via its framework hook. Cloudflare v5 is [generated from its OpenAPI spec by Stainless](https://github.com/cloudflare/terraform-provider-cloudflare/tree/0e040ec1e5f26a6b56da37802cb05bc3457ec65b) (3,425 files carry that header).
- Runtime memory: a user managing 17 regions on 5 accounts measured max RSS of 2,645 MB (v4.66.1) → 3,654 MB (v4.67.0) during refresh ([#31722](https://github.com/hashicorp/terraform-provider-aws/issues/31722), closed Nov 2026). Linked in-process by Upjet, the AWS provider averaged 405 MiB with 1,000 resources, down from 1.23 GiB via the CLI ([Crossplane blog](https://blog.crossplane.io/new-providers-for-crossplane-donated-by-upbound-bring-up-to-4x-cost-savings/)).

### Inferences
- Google: convert 1,065 YAML files plus custom-code templates, not 1.55M generated lines.
- Kubernetes: skip the provider; use OpenAPI and server-side apply directly.

### Gaps
- No first-party idle memory figure for provider v6 found; third-party numbers (100–800 MB per instance) conflict. I did not run provider binaries.

## Mechanical code versus accumulated knowledge

### Takeaway
Most lines are mechanical, but the dangerous part is small, scattered and invisible in schemas: error strings, waiter states, and diff rules.

### Cited Findings
Share of the 1,763 AWS resource files containing each pattern (regex, approximate) [M]:

| Pattern | Files | Occurrences |
|---|---|---|
| Error-type/code special cases (mostly not-found) | 91% | 4,013 |
| ForceNew / RequiresReplace | 89% | 6,621 |
| Waiters | 31% | 2,404 |
| Retries | 29% | 1,232 |
| Propagation timeouts | 16% | 499 |
| DiffSuppress | 12% | 607 |
| CustomizeDiff / ModifyPlan | 9% | 261 |
| State upgraders | 2% | 43 |

- **Example 1, waiter.** [`waitDBInstanceAvailable`](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/internal/service/rds/instance.go#L3094-L3135) lists 17 pending states, accepts `storage-optimization` as success, waits 1 minute first, polls every 10 s, and needs **3 consecutive** hits. AWS's own Smithy waiter `DBInstanceAvailable` accepts only `available`, with a 30 s minimum delay [M, [api-models-aws](https://github.com/aws/api-models-aws)].
- **Example 2, delete.** [`aws_db_instance` delete](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/internal/service/rds/instance.go#L2510-L2556): if the API says "disable deletion pro…" while config has protection off, it modifies the instance, retries on IAM propagation text and on "your request later", waits, then deletes again. "Is already being deleted" counts as success.
- **Example 3, diff.** [`allocated_storage`](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/internal/service/rds/instance.go#L103-L128) suppresses the diff when storage autoscaling has grown the disk past the configured size. A naive controller would try to shrink a production database. Also, read-replica creation [drops the parameter group and retries](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/internal/service/rds/instance.go#L985-L993) for engines that reject it.
- The AWS tracker has 8,982 issues labelled `bug` over its life, 1,244 still open [M via GitHub search].

### Inferences
- `expand*/flatten*` functions are only ~14% of resource SLOC [M]; newer code uses reflection (AutoFlex, 25% of files). Translating this plumbing to Rust has no value, since a generated mapper replaces it.
- Terraform's schema is a lossy type source: SDK v2 collapses unset and `false` ([KCC design note](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/docs/design-decisions/boolean-handling-in-tf-based-resources.md)). Copying it would import a known defect.

### Gaps
- Regexes miss behaviour inside shared helpers, so "43% behaviour-free" is an upper bound.

## Alternative sources of truth

### Takeaway
Every major cloud publishes a model good enough for types and CRUD skeletons. None captures the retry, waiter and normalization knowledge fully.

### Cited Findings
- **CloudFormation registry** (us-east-1 [schema bundle](https://schema.cloudformation.us-east-1.amazonaws.com/CloudformationSchema.zip), fetched 12-19) [M]: 1,957 types, 314 namespaces. `primaryIdentifier` 100%, `readOnlyProperties` 89%, `createOnlyProperties` 88%, update handler 86%, tagging 93%, handler IAM permissions 95%, `writeOnlyProperties` 28%, `propertyTransform` 6%, conditional create-only 3%. 96 types have no handlers.
- `AWS::RDS::DBInstance` shows real depth: 101 properties, 14 create-only, 16 conditionally create-only, 16 write-only, 19 normalization transforms such as `$lowercase(DBInstanceIdentifier)` [M].
- The awscc provider, [generated from these schemas](https://www.hashicorp.com/blog/aws-and-awscc-terraform-providers-better-together), lists 1,850 resource schemas with 64 suppressed [M]. HashiCorp positions it as a complement to `aws`.
- Pulumi also recommends [starting with the bridged AWS provider](https://github.com/pulumi/pulumi-aws-native) and adding Cloud Control resources as needed.
- Operation support varies by type: for example, `AWS::EC2::PlacementGroup` lacks update and `AWS::ApiGateway::Method` lacks list ([AWS](https://docs.aws.amazon.com/cloudcontrolapi/latest/userguide/supported-resources.html)).
- **Smithy** ([api-models-aws fb6d69a](https://github.com/aws/api-models-aws), 12-18) [M]: 459 service models, 20,954 operations, 833 resource shapes in 142 services. Only 443 waiters in 86 services, and 276 of 6,057 errors marked retryable.
- **Google:** Magic Modules YAML is hand-maintained; the repo includes an [OpenAPI-to-YAML bootstrapper](https://github.com/GoogleCloudPlatform/magic-modules/tree/da3b697774a6a0072dfa40b780817dce58165c07/mmv1/openapi_generate). Of provider files, 2,937 are marked MMv1 and 2,213 Handwritten [M]. Behaviour sits in the overlay: 582 diff-suppress, 547 custom-flatten, 375 custom-expand entries.
- **Azure:** azapi bundles generated types for 3,575 resource types and 37,155 type@version pairs [M]. In [azure-rest-api-specs da3bbe59](https://github.com/Azure/azure-rest-api-specs), 234 of 312 service folders with a `resource-manager` directory have management TypeSpec [M, path match].

### Inferences
- Crude name matching finds a CRUD-capable CloudFormation type for at least 60% of AWS Terraform resources [M, lower bound]. Misses are largely sub-resources (`aws_sqs_queue_policy`, `aws_iam_access_key`, `aws_dynamodb_table_item`), which a good design folds into parents or commands anyway.
- Cloud Control gives AWS-run handlers with waiting built in, so it is the cheapest broad AWS backend. Its faults are opaque and unfixable by us, so popular resources should call service APIs directly.

### Gaps
- AWS's page says Cloud Control ["has no quotas"](https://docs.aws.amazon.com/general/latest/gr/cloudcontrolapi.html); real throttling needs a load test.

## Precedents: wrapping and generating

### Takeaway
Wrapping buys coverage fast but leaks state-handling bugs. Pure generation buys freshness but lost on usability. The surviving projects are hybrids.

### Cited Findings
- **KCC:** three generations coexist: Terraform wrapper, DCL wrapper, direct. Google recommends direct because it uses less CPU/memory, converges faster, reports structured diffs and populates observed state ([docs](https://docs.cloud.google.com/config-connector/docs/concepts/controller-types)). Today 624 of 899 kinds default to direct, 206 Terraform, 65 DCL [M]. Caveat: 671 of 938 CRDs are alpha-only [M].
- Failure causes KCC documents: server-side defaults, perpetual PATCH loops, computed fields, casing/URL format differences ([guide](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/tests/README.MigrationTesting.md)). Shipped regressions include an infinite update loop in `ContainerNodePool` and false diffs in `AlloyDBCluster` on takeover ([release notes](https://docs.cloud.google.com/config-connector/docs/release-notes)).
- KCC agent retro, 8–18 Nov: 172 PRs, 166 merged, and 261 human feedback items across 117 PRs ([retro](https://github.com/GoogleCloudPlatform/k8s-config-connector/blob/c49d1c6776b20a18236c21eaf40b48ae71096af9/.agents/journals/retro/2026-11-18.md)). Typical faults: unrelated dependency bumps, missing update fixtures, silently dropped field mappings, out-of-scope generator edits.
- **Upjet** open bugs: [#786](https://github.com/crossplane/upjet/issues/786) permanent diff loop on dynamic types, [#794](https://github.com/crossplane/upjet/issues/794) spurious diff on empty collections, [#725](https://github.com/crossplane/upjet/issues/725) replacement triggered before late-initialization, [#722](https://github.com/crossplane/upjet/issues/722) above. It now ships a [gRPC diff/plan server](https://github.com/crossplane/upjet/blob/cfb9bfc472de0384251eaf1fd2c46ab2aa3741a2/docs/diff-server.md) that plans offline and reports `ACTION_REPLACE`.
- **Pulumi:** google-native is [archived and unmaintained](https://github.com/pulumi/pulumi-google-native), replaced by the Terraform-bridged provider. aws-native (v1.89.0, 12-07) and azure-native (v3.32.2, 12-14) are active. The bridge's maintainers opened [table-driven diff tests](https://github.com/pulumi/pulumi-terraform-bridge/issues/1282) after a growing set of diff bugs.
- **ACK:** 93 active controller repositories [M].

### Inferences
- Azure sustains a native generated provider because ARM is uniform. Google-native failed although APIs were typed. Uniform lifecycle semantics matter more than typed schemas.
- Upjet's bugs come mostly from replacing Terraform Core's state handling. A bridge must keep Core's exact sequence (upgrade, refresh, plan, apply, private state).

### Gaps
- Pulumi gives no detailed public reason for dropping google-native beyond recommending the bridged provider.

## Rust cloud SDKs

### Takeaway
AWS and Google are usable now. Azure has no management-plane crates, so ARM needs our own generic REST client.

### Cited Findings
- AWS: 443 service crates at [release-2026-12-18](https://github.com/awslabs/aws-sdk-rust/releases) [M].
- Google: [GA since 1.0](https://cloud.google.com/blog/topics/developers-practitioners/now-available-rust-sdk-for-google-cloud) (Sept 2025); 146 generated cloud packages including compute and SQL in the [repo](https://github.com/googleapis/google-cloud-rust) [M].
- Azure: [GA in May 2026](https://devblogs.microsoft.com/azure-sdk/from-beta-to-stable-announcing-the-azure-sdk-for-rust-ga/) for core, identity, Key Vault and storage. The [`sdk` directory](https://github.com/Azure/azure-sdk-for-rust/tree/main/sdk) has no resource-manager crates [M].
- Local build test [M] (10-core Apple silicon, rustc 1.99, `opt-level=s`, thin LTO, stripped, one API call per service): RDS 71 s, 9.8 MB; RDS+S3+IAM+SQS 80 s, 11.3 MB; EC2 134 s, 8.7 MB. The EC2 crate source is 92 MB.

### Inferences
- Binary size is a non-issue if controllers are split by service group: tens of MB against 814 MB. Real controllers call more operations, so these are lower bounds.

### Gaps
- Build memory and a full multi-service build were not measured.

## LLM translation evidence, model choice and cost

### Takeaway
Agentic ports of 500K+ lines now succeed when a strong test suite exists, using frontier models and leaving some semantic regressions. Small models suit extraction.

### Cited Findings
- **Go→Rust research:** Oxidizer validated 73% of functions for I/O equivalence on projects up to 6.6K lines ([2412.08035](https://arxiv.org/abs/2412.08035)). A Feb 2026 Amazon follow-up reports 95.83% average on six small repos, and shows success on functions with external APIs falling to 0% without library mapping ([2602.18534](https://arxiv.org/html/2602.18534v1)). Earlier one-shot work got 21–47% ([2405.11514](https://arxiv.org/html/2405.11514v3)).
- **Bun, Zig→Rust:** 535,496 lines in ~4 months; 5.9B uncached input, 690M output and 72B cached tokens, about $165K; 19 subtle semantic regressions despite over 1M assertions ([InfoQ](https://www.infoq.com/news/2026/09/bun-ai-rewrite-zig-rust-4-months/)).
- **GitHub Copilot runtime, TypeScript→Rust:** 832,378 production lines in 14.5 weeks, primarily one developer, "dozens" of regressions, some in stable releases. Only 1.7% of compiler errors were ownership/lifetime. Input was 96.2% cache reads. Claude Haiku was pinned to explore and task subagents, larger models ported ([GitHub](https://blog.github.com/ai-and-ml/generative-ai/migrating-the-github-copilot-runtime-to-rust-using-copilot/)). Press puts tokens at about $120K ([The Register](https://theregister.com/devops/2026/09/18/microsoft-agentically-ports-copilot-runtime-to-rust-for-120k/5297549), search excerpt only).
- **Google:** 39 migrations, 93,574 edits, 69% LLM-generated, about 50% time saved ([2504.09691](https://arxiv.org/abs/2504.09691)). **Airbnb:** ~3,500 test files in six weeks, 97% automated ([InfoQ](https://www.infoq.com/news/2025/03/airbnb-llm-test-migration/), search excerpt).
- **Prices per MTok** (input / output / cache read; batch halves input and output) ([Anthropic pricing](https://platform.claude.com/docs/en/about-claude/pricing)):

| Model | Input | Output | Cache read |
|---|---|---|---|
| Haiku 5.5, prompts ≤100K tokens | $0.10 | $0.50 | $0.01 |
| Haiku 5.5, prompts >100K tokens | $0.50 | $2.50 | $0.05 |
| Sonnet 5.5 | $2 | $10 | $0.10 |
| Opus 5.5 | $4 | $20 | $0.20 |
| Fable 5.2 | $8 | $40 | $0.20 |

- About 2.5 characters per token on the current tokenizer ([models overview](https://platform.claude.com/docs/en/models/overview)).

### Inferences
Cost for all AWS resource + helper code (765K SLOC) [E]:
- **Floor, unrealistic:** source is ~27 MB (~11M tokens). One clean loop per resource (80K cache-write, 1M cache-read, 50K output) is ~$0.05 on Haiku, about $80 in total.
- **Anchored:** Bun's token volumes per source line × AWS lines, ignoring cache-write premium and any extra retries by weaker models: Haiku **$2.4K** (≤100K prompts) to $12K (>100K); Sonnet **$37K**; Opus 5.5 **$74K**; Fable 5.2 $127K. Check: Bun's volumes at Fable 5 list prices give $165.5K, matching the report.
- **Suggested mix:** Haiku on everything ($2.4K), Sonnet on ~40% ($15K), Opus on the 102 largest (~$17K): **about $35K; plan for $10K–$100K**. Azure adds roughly 0.8×; Google less, from YAML.
- Keep Haiku prompts under 100K tokens; above that the price is 5×.
- Reliable for Haiku: filling a fixed extraction schema with citations, naming maps, doc and fixture drafts, log triage. Use larger models for CustomizeDiff logic, multi-step updates, waiter design and judging whether a trace difference matters.

### Gaps
- No published benchmark of any Haiku model on Go→Rust. Run a 50-resource pilot (stratified by size and behaviour) before committing.
- KCC's retro lists "Cost / Merged PR" of 6M–104M without a unit; it may be tokens.

## Verification at scale

### Takeaway
Equivalence cannot be proven, because the reference is undocumented remote behaviour. "Equivalent enough" can be defined and gated: same plan class, same writes, zero writes on adoption.

### Cited Findings
- KCC's four phases: legacy create → legacy re-reconcile (baseline) → direct takeover (any POST/PUT/PATCH/DELETE fails the test) → direct re-reconcile. The repo holds 1,853 `_http.log` golden traces, 295 recorded with the old controller on the same fixtures, and 57 full takeover runs [M]. It also needs ~216K lines of hand-kept GCP mocks [M].
- The AWS provider has [go-vcr support](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/docs/go-vcr.md) with record and replay modes; some test styles still cannot replay reliably. I found no recordings in the repository. Google's acceptance tests are [VCR-based](https://googlecloudplatform.github.io/magic-modules/test/run-tests/).
- **LocalStack:** since 23 March 2026 a single image requires an account and token ([blog](https://blog.localstack.cloud/localstack-single-image-next-steps/)); the open-source repo is [archived](https://github.com/localstack/localstack). The free Hobby plan is non-commercial; RDS, ECS and ELB need a paid plan ([licensing](https://docs.localstack.cloud/aws/licensing/)).
- **Floci** (MIT, v2.7.0, 12-15, ~32.6K stars) claims no token, real Docker-backed RDS/EC2/EKS/Lambda, and works with the standard Terraform AWS provider ([repo](https://github.com/floci-io/floci)). **moto** 5.2.7 is active ([releases](https://github.com/getmoto/moto/releases)).

### Inferences
- **Acceptance gate per resource:** (a) same classification (no-op / update / replace) as the original provider's `PlanResourceChange` over mutated configs; (b) same normalized set of write calls on create/update/delete; (c) zero writes on adoption and repeat reconcile; (d) injected error codes lead to the same retry/fail class; (e) 100% of extracted behaviour rows covered by a test or explicitly waived.
- (a) runs offline against the unmodified provider binary, so it scales to thousands of generated cases per resource at almost no cost. This makes the bridge valuable even where the native path wins.
- Replay cannot require byte-identical traffic: call order, polling count and SDK headers differ. Compare normalized writes; treat reads as free.
- Emulators find crashes, not parity. Their waiters, error strings and eventual consistency differ from AWS.
- Real-cloud time [E]: 1,769 resources × 2 fixtures × 15 min ÷ 50 parallel ≈ 18 hours per pass. Account quotas will lengthen it.

### Gaps
- No published cost for a full AWS acceptance run; HashiCorp only warns that tests [cost real money](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/docs/running-and-writing-acceptance-tests.md). Budget from the pilot.
- Emulator claims come from vendors and were not tested.

## Loadable controllers

### Takeaway
Do not build one controller per resource type. Use one engine per provider family (native process, started on demand), types as data packs, and WASM components for custom hooks.

### Cited Findings
- WASI 0.3.0 was ratified 11 June 2026, adding native async; Wasmtime 46 ships it with component async on by default ([Bytecode Alliance](https://bytecodealliance.org/articles/WASI-0.3)). Wasmtime's own WASI 0.3 HTTP module still calls itself ["experimental, unstable and incomplete"](https://docs.wasmtime.dev/api/src/wasmtime_wasi_http/p3/mod.rs.html), so build on WASI 0.2 HTTP first.
- AWS SDK for Rust can run in WASM through [`aws-smithy-wasm`](https://docs.rs/aws-smithy-wasm), which sends HTTP via the host (WASI 0.2).
- WASM Kubernetes operators cut memory 64% against container-based ones in a 2022 prototype ([2209.01077](https://arxiv.org/abs/2209.01077)).
- Wasmtime's fast start relies on ahead-of-time compilation, pooling and copy-on-write memory ([docs](https://docs.wasmtime.dev/examples-fast-instantiation.html)).
- Crossplane found provider memory driven by cached CRD schemas (~2,000 CRDs) and Secrets, not managed resources; the fix cut it 80–95% ([blog, Oct 2026](https://blog.crossplane.io/cutting-provider-memory-by-80-crossplane-runtime-v2-4-and-client-caching/)).

### Inferences

| Option | Isolation | Credentials | Hot upgrade | Fit |
|---|---|---|---|---|
| Process per provider family | OS sandbox (seccomp, cgroup) | in process | drain and restart | **Default** for native engines; required for the bridge |
| WASM component | strong, per instance | host signs requests; guest never sees keys | swap component | **Hooks and third-party extensions**; whole controllers later |
| Dynamic library | none | shared | unsafe unload | Reject: no stable Rust ABI, one crash kills the host |

- Load schemas lazily and by version; Crossplane shows schema caches dominate memory.
- Idle engines should exit: the control plane keeps the event stream, deadlines and poll schedule, then starts the engine on demand.
- Most cloud APIs do not push changes, so "event-driven" controllers still poll for waiters and drift.

### Gaps
- No published component size for AWS SDK code or cold-start figures found; the WASM target was not installed, so not measured.

## Upkeep and licensing

### Takeaway
Treat conversion as a continuous compiler pass over upstream commits. Keep MPL-derived material in separate MPL files. Not legal advice.

### Cited Findings
- 2026 release counts to date [M]: aws 52, google 48, azurerm 43, cloudflare 31. The AWS changelog for 2026 has 772 enhancement and 463 bug-fix entries; 1,142 entries touch 508 distinct resources (29%) [M, [changelog](https://github.com/hashicorp/terraform-provider-aws/blob/2e4ba701d5030e9bbf4d842475a86919164cf8b9/CHANGELOG.md)]. 1,164 PRs merged from 19 June to 18 Dec [M].
- AWS provider files carry "Copyright IBM Corp. 2014, 2026" and `MPL-2.0`. MPL §1.10 defines Modifications to include "any new file in Source Code Form that contains any Covered Software" ([license](https://www.mozilla.org/en-US/MPL/2.0/)).
- Files with no MPL code may carry other terms in a Larger Work, and executables may use a license of your choice if covered source is available ([FAQ Q8, Q11](https://www.mozilla.org/en-US/MPL/2.0/FAQ/)). The FAQ does not address translation.
- Model sources are more permissive than providers [M, license files]: AWS API models Apache-2.0, azure-rest-api-specs MIT, KCC Apache-2.0. The Magic Modules license file puts `mmv1/third_party/terraform/*` (the hand-written code) under MPL-2.0 and everything else, including product YAML and templates, under Apache-2.0; azapi is MPL-2.0.
- LLM ports are contested: one practitioner kept the original license and treated the port as [a derivative work](https://simonwillison.net/2026/Jan/11/answers/); the chardet LGPL→MIT rewrite dispute is [unresolved](https://lwn.net/Articles/1061534/).

### Inferences
- Conservative rule: line-by-line translated Rust is MPL-2.0 with notices preserved. Code generated from cloud API models avoids this. The CloudFormation schema bundle's terms were not checked.
- Extracted facts (an error code, a timeout) are lower risk than translated functions, but counsel should confirm. Recording upstream file, line and commit for every behaviour row serves attribution and upkeep.

### Gaps
- No case law or official guidance found on LLM translation of MPL code.

## Where the evidence contradicts the proposal

### Takeaway
The goal holds; the route changes.

### Inferences
- **"Convert provider code via Haiku."** Use Haiku to extract behaviour; generate code deterministically; use larger models for hooks and adjudication.
- **"Capture schema from Terraform providers."** Use cloud models first. Terraform schemas are a compatibility overlay.
- **"Loadable controller per resource."** Load data packs into a shared engine.
- **Earlier "bridge only" design.** Right about fidelity risk, and right as fallback and oracle. As the end state it keeps large Go processes, Terraform's null/zero ambiguity and no typed commands.
- **Order of work.** Start with the bridge plus a generic ARM and Cloud Control engine, then go native for the 50–100 most-used resources, and let usage decide the rest.
