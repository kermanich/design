# Raw results, 2026-12-19, arm64 Darwin, rustc 1.99.0 (b940084d7 2026-09-28)

## proto core
```
2000 seeds x 40 resources; counts are resources

variant                       dup  orphan  missing wrongdel   emptied  parked   swept  unsettled  bad by class token/named/tagged/bare
everything on                   0       0        0        0         0    9383      86          0  [0, 0, 0, 0]
   (80000 resources, 10722460 calls, 72982 crashes, 54047 freezes)
no intent record             5410    6103        0        0         1    2031   19771        998  [0, 0, 0, 6103]
no intent, no sweep         16320   18568        0        0         0    1801       0       3132  [6125, 21, 6287, 6135]
no settle wait                  0       0        0        0         0    9404    2387          0  [0, 0, 0, 0]
no settle, no sweep          1787    2150        0        0         0    9390       0        370  [0, 1, 2149, 0]
store accepts old epochs        0       0        0        0         0    9231      48          0  [0, 0, 0, 0]
no lease recheck                0       0        0        0         0    9350     190          0  [0, 0, 0, 0]
no leases at all                0       0        0        0         0    9034      77          0  [0, 0, 0, 0]
no leases, no intent         4842    5556        0        0         0    2101   17093        930  [0, 0, 0, 5556]
no sweep                       69      84        0        0         0    9378       0         15  [0, 1, 83, 0]
names reused                    0       0        0     3182         3    9919      90        651  [0, 0, 0, 0]
missing = recreate              0       0        0        0      2073    7426      84          0  [0, 0, 0, 0]
bare types retried           5389    6100        0        0         0    2103      95        993  [0, 0, 0, 6100]
no freezes (easy mode)          0       0        0        0         0    7668       0          0  [0, 0, 0, 0]
```

## proto rollout
```
variant (per 1000 services)          runs  replaced   rollbk  again     stuck ends bad   != Gitbad traffic  low secs
as designed, with the fixes          8770      2947     3075      0         0        0        0      0.99%     12986
new rollout ends the old watch       8775      2949     3035      0         0        6        0      1.49%     12938
no rejected marker                 429013      4745   421069 420198         0        1      258      2.30%     13510
no data counts as healthy            8775      2975     2820      0         0      251        1      2.58%    275599
no progress deadline                 8812      3382     2244      0        23        0      100      0.98%     13134
no watch after 100%                  8807      2977     2652      0         0      135        0      9.47%     12892
scaling is part of the version      12781      5926     3362      9         0        0        0      1.18%     13086
no crashes                          10738      2739     3565      0         0        0        2      0.29%      8893
```

## proto git
```
=== what sync does

# package shop added, nobody uses it
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan -

# three targets pin it
  eu-dev   planned CREATE /shop/PostgresDatabase/main; CREATE /shop/Service/web
  eu-prod  planned CREATE /shop/PostgresDatabase/main; CREATE /shop/Service/web
  us-prod  planned CREATE /shop/PostgresDatabase/main; CREATE /shop/Service/web

# unrelated commit in the monorepo
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan -

# package edited, no pin raised
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan -

# pin raised for dev only
  eu-dev   planned UPDATE /shop/Service/web
  eu-prod  no plan -
  us-prod  no plan -

# broken YAML in dev
  eu-dev   planned HOLD targets/dev: targets/dev/web.yaml: did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 7
  eu-prod  no plan -
  us-prod  no plan -

# broken target.yaml in prod-eu
  eu-dev   no plan HOLD targets/prod-eu: target.yaml unreadable: did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 15
  eu-prod  no plan HOLD targets/prod-eu: target.yaml unreadable: did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 15
  us-prod  no plan HOLD targets/prod-eu: target.yaml unreadable: did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 15

# both repaired
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan -

# pin to a commit that does not exist
  eu-dev   no plan -
  eu-prod  no plan HOLD targets/prod-eu: pin shop@1111111 is not on main
  us-prod  no plan -

# folder copied as a template, id included
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan REFUSE targets/prod-us2: copied folder, id t-prod-us belongs to targets/prod-us

# folder renamed
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan MOVE targets/prod-us -> targets/americas

# database removed from the package
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan -

# dev pins the package without the database
  eu-dev   planned DELETE /shop/PostgresDatabase/main
  eu-prod  no plan -
  us-prod  no plan -

# whole prod-us target folder removed
  eu-dev   no plan -
  eu-prod  no plan -
  us-prod  no plan DETACH targets/americas: 2 resources keep running, unmanaged

# prod-eu retired
  eu-dev   no plan -
  eu-prod  planned DELETE /shop/PostgresDatabase/main (retired); DELETE /shop/Service/web (retired)
  us-prod  no plan -

# repository emptied
  eu-dev   no plan DETACH targets/dev: 1 resources keep running, unmanaged
  eu-prod  no plan FORGET targets/prod-eu (retired, nothing left)
  us-prod  no plan -

# history rewritten
  eu-dev   STOP history was rewritten

# emptied by mistake, then reverted (as version 1 of IDEA.md describes it)
  first sync: 2 creates
  emptied:    DETACH targets/dev: 2 resources keep running, unmanaged
  reverted:   CREATE /shop/PostgresDatabase/main; CREATE /shop/Service/web

# emptied by mistake, then reverted (detached resources remembered)
  first sync: 2 creates
  emptied:    DETACH targets/dev: 2 resources keep running, unmanaged
  reverted:   REATTACH targets/dev

# second repository, allowed only /payments
  eu-dev   CREATE /payments/Queue/q; REFUSE targets/sneaky: payments may not write /shop

=== state repository
takeover race: 2 homes, 100 steps, decided 100 steps, twice 0, rejected pushes 100, steps per home [0, 100], 12.9s
takeover race: 5 homes, 100 steps, decided 100 steps, twice 0, rejected pushes 400, steps per home [20, 15, 34, 5, 26], 16.3s
state wave: 200 installations x 2 reports = 400 pushes in 5.6s on a local server (72/s), p50 149ms, p99 230ms, failed 0; one read of 200 branch heads 22ms
  the same wave at GitHub's recommended 6 pushes a minute: 67 minutes in one repository

=== rollouts over 12 installations in groups of 1, 4 and 7
rollout: finished; versions by installation [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2]; 3.8s, 29 pushes, 989 git commands
rollout: stopped at group 1, broken [3], pins lowered; versions by installation [2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]; 3.0s, 24 pushes, 794 git commands
  home 0 dies after announcing group 1, before raising its pins
  home 1 takes over at group 1
rollout: finished; versions by installation [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2]; 6.6s, 30 pushes, 1294 git commands
```

## proto scale
```
loaded 100000 resources, 313 MiB of JSON, in 2.3s; file 514 MiB
reopened in 4.9ms; at rest 61.1 MiB RSS (process baseline 2.0)
found the 78 timers due in the next minute in 14.2µs
compared every resource with its last seen state on one core in 628.2ms (159175/s), 100000 unchanged, 95.0 MiB RSS
durable writes with their audit entry, 1 per commit: 212/s
durable writes with their audit entry, 50 per commit: 5121/s
starting an engine process: 1.5ms median
```

## proto reopen
```
fresh process: open and find 78 due timers in 4.8ms, 3.3 MiB RSS (baseline 2.0)
```

## proto types
```
types 1957, schema files 15.6 MiB, loaded in 224.322375ms, compact registry costs 6.5 MiB RSS (3.4 KiB per type)
same types as raw JSON trees: 85.8 MiB RSS (1957 docs)

usable through the generic API: 1861 (95%)
create safety without a token: we choose the identifier 534 (29%), only tags 982 (53%), neither 345 (19%)
no update call 184 (10%), no list call 80 (4%)

settable top-level properties: 12461
  cannot be read back, so drift is invisible    1080 (9%)
  cloud rewrites the value                      224 (2%)
  depends on nested field                       101 (1%)
  estimated: may replace                        143 (1%)
  exact: replace                                4388 (35%)
  exact: update in place                        7798 (63%)
  no update call, yet not marked as replace     31 (0%)
types with at least one 'may replace': 45 (2%), with an unreadable field: 505 (27%)

cfn-lint's hand-kept list of types that hold data: 29 (1%). The schemas themselves mark none.
AWS::RDS::DBInstance may-replace fields: ["AutoMinorVersionUpgrade", "AvailabilityZone", "BackupRetentionPeriod", "DBClusterSnapshotIdentifier", "DBParameterGroupName", "DBSnapshotIdentifier", "Engine", "MultiAZ", "PerformanceInsightsKMSKeyId", "PreferredMaintenanceWindow", "RestoreTime", "SourceDBClusterIdentifier", "SourceDbiResourceId", "SourceDBInstanceAutomatedBackupsArn", "SourceDBInstanceIdentifier", "UseLatestRestorableTime"]

replacement rules, cloud model against the Terraform provider: 775 matched types, 5089 provider arguments, 3682 matched by name, 3513 compared
  same answer 3185 (91%)
  cloud model says 'depends' 54 (2%)
  only Terraform replaces 160 (5%)
  only the cloud model replaces 114 (3%)
  sample, only Terraform: aws_apigatewayv2_api.credentials_arn, aws_appstream_image_builder.display_name, aws_cloudfront_distribution_tenant.distribution_id, aws_cognito_identity_pool.identity_pool_name, aws_datasync_location_s3.s3_storage_class, aws_ebs_volume.encrypted, aws_vpn_gateway_route_propagation.vpn_gateway_id, aws_evidently_segment.name, aws_glue_ml_transform.name, aws_kms_key.multi_region, aws_lex_bot.name, aws_organizations_account.role_name, aws_sagemaker_inference_component.endpoint_name, aws_transfer_certificate.usage
  sample, only cloud model: aws_acmpca_certificate.api_passthrough, aws_cloudfront_distribution_tenant.name, aws_comprehend_document_classifier.volume_kms_key_id, aws_comprehend_entity_recognizer.vpc_config, aws_dms_replication_task.replication_instance_arn, aws_vpc_encryption_control.vpc_id, aws_ecr_pull_through_cache_rule.custom_role_arn, aws_glue_schema.schema_definition, aws_msk_replicator.replicator_name, aws_neptune_event_subscription.sns_topic_arn, aws_quicksight_data_set.aws_account_id, aws_quicksight_vpc_connection.aws_account_id, aws_s3files_mount_target.ip_address_type, aws_sagemaker_project.project_description
```

## proto helm
```
chart                    docs workloads  need API  secrets  CRDs   custom   hooks  verdict
airflow                    39        10         3        7     0        0       5  partly: api-server, triggerer, worker
argo-cd                    58         8         6        2     3        0       4  partly: argocd-applicationset-controller, argocd-notifications-controller, argocd-server, argocd-dex-server
cert-manager               44         4         4        0     0        2       4  needs Kubernetes: cert-manager-cainjector, cert-manager, cert-manager-webhook, cert-manager-startupapicheck
external-secrets           45         3         2        1    25        2       0  partly: external-secrets-cert-controller, external-secrets
gitea                      30         4         0        5     0        0       0  translates
grafana                    12         1         0        1     0        0       0  translates
harbor                     31         7         0        8     0        0       0  translates
ingress-nginx              18         3         3        0     0        1       7  needs Kubernetes: ingress-nginx-controller, ingress-nginx-admission-create, ingress-nginx-admission-patch
jenkins                    14         1         1        1     0        0       0  needs Kubernetes: jenkins
kube-prometheus-stack     137         6         5        3    10       52       7  partly: grafana, kube-state-metrics, kube-prometheus-stack-operator, kube-prometheus-stack-admission-create
metrics-server              9         1         1        0     0        1       0  needs Kubernetes: metrics-server
nextcloud                   3         1         0        1     0        0       0  translates
podinfo                     5         1         0        0     0        0       0  translates
postgresql                  7         1         0        1     0        0       0  translates
prometheus                 23         5         2        0     0        0       0  partly: kube-state-metrics, prometheus-server
redis                      14         2         0        1     0        0       0  translates
vault                      13         2         2        0     0        1       0  needs Kubernetes: vault-agent-injector, vault

translates 7: gitea, grafana, harbor, nextcloud, podinfo, postgresql, redis
partly 5: airflow, argo-cd, external-secrets, kube-prometheus-stack, prometheus
needs Kubernetes 5: cert-manager, ingress-nginx, jenkins, metrics-server, vault

what a translation has to support (number of charts):
   9  stable names and ordered start (StatefulSet)
   8  pod setting enableServiceLinks
   7  pod setting hostNetwork
   6  registers itself inside the Kubernetes API (webhook or APIService)
   5  install and upgrade hooks (order of jobs)
   5  own identity as a variable (metadata.namespace)
   5  pod setting dnsPolicy
   5  pod setting hostIPC
   4  Kubernetes DNS names written into settings
   4  own identity as a variable (metadata.name)
   4  own identity as a variable (status.podIP)
   2  one copy per node (DaemonSet)
   2  pod setting hostPID
   2  pod setting shareProcessNamespace
   2  volume type hostPath
   1  cluster object IngressClass
   1  custom resources for somebody else's operator
   1  own identity as a variable (spec.nodeName)
   1  own identity as a variable (status.hostIP)
   1  pod setting dnsConfig
   1  pod setting priorityClassName
```

## grading of Haiku's extraction
```
efs_file_system                 force_new  truth   5 found   5 exact   5 invented 0
efs_file_system                 waiter     truth   2 found   2 exact   2 invented 0
elasticache_replication_group   force_new  truth  12 found  12 exact  12 invented 0
elasticache_replication_group   retry      truth   2 found   2 exact   2 invented 0
elasticache_replication_group   waiter     truth   3 found   3 exact   3 invented 0
elbv2_load_balancer             force_new  truth   5 found   5 exact   5 invented 0
elbv2_load_balancer             retry      truth   3 found   3 exact   1 invented 0
     line 1256 ('tfresource.RetryUntilEqual', ['NOT REPORTED amazon-elb', 'NOT REPORTED +name) \t\tif err != nil { \t\t\treturn 0, err \t\t}  \t\tfor _, v := range networkInterfaces { \t\t\tif v.Attachment == nil { \t\t\t\tcontinue \t\t\t}  \t\t\tif ipv4IPAMPoolID != '])
     line 1300 ('tfresource.RetryUntilEqual', ['NOT REPORTED amazon-aws'])
elbv2_load_balancer             waiter     truth   2 found   2 exact   2 invented 0
kms_key                         force_new  truth   5 found   5 exact   5 invented 0
kms_key                         retry      truth   4 found   4 exact   3 invented 0
     line 328 ('tfresource.RetryWhenNewResourceNotFound', ['NOT REPORTED reading KMS Key (%s): %w', 'NOT REPORTED reading KMS Key (%s) rotation enabled: %w', 'NOT REPORTED policy contains invalid JSON: %w', 'NOT REPORTED reading KMS Key (%s) policy: %w', 'NOT REPORTED listing tags for KMS Key (%s): %w'])
kms_key                         waiter     truth   1 found   1 exact   1 invented 0
rds_instance                    force_new  truth  18 found  18 exact  18 invented 0
rds_instance                    retry      truth   9 found   9 exact   8 invented 0
     line 2514 ('tfresource.RetryWhen', ['NOT REPORTED InvalidDBInstanceState: RDS is configuring Enhanced Monitoring or Performance Insights for this DB instance. Try your request later.'])
rds_instance                    waiter     truth   6 found   6 exact   6 invented 0
sqs_queue                       force_new  truth   3 found   3 exact   3 invented 0
sqs_queue                       retry      truth   3 found   3 exact   3 invented 0
sqs_queue                       waiter     truth   2 found   2 exact   2 invented 0
{'force_new truth': 48, 'force_new found': 48, 'force_new exact': 48, 'force_new invented': 0, 'waiter truth': 16, 'waiter found': 16, 'waiter exact': 16, 'waiter invented': 0, 'retry truth': 21, 'retry found': 21, 'retry exact': 17, 'retry invented': 0}
```
