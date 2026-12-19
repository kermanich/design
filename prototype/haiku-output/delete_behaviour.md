# Delete behaviour of four Terraform AWS provider resources

Source: the four Go files in `scratchpad/haiku/in/`, read in full. Line numbers refer to those files. Anything called from the delete path that is not defined in the same file is marked "defined elsewhere". Each list is in execution order.

Common note: all four delete functions return an empty diagnostics list on success. The SDK then removes the resource from state. None of them reads the `timeouts` block except where stated.

---

## 1. `aws_db_instance` (rds_instance.go, `resourceInstanceDelete`, L2488–2562)

1. **L2490** Create the RDS client. No AWS call.

2. **L2492–2495** Build `DeleteDBInstanceInput`:
   - `DBInstanceIdentifier` = the user-facing `identifier` (L2493), not the DbiResourceId.
   - `DeleteAutomatedBackups` = `delete_automated_backups` (schema L250–254, default **true**). User setting.

3. **L2497–2507** Choose the final snapshot. No AWS call. Errors here stop the delete before any AWS call.
   - If `skip_final_snapshot` is true (schema L665–669, default **false**): `SkipFinalSnapshot=true`. No final snapshot.
   - Otherwise: `SkipFinalSnapshot=false`, and `final_snapshot_identifier` (schema L334–343) must be set. If it is empty, the function returns the error `final_snapshot_identifier is required when skip_final_snapshot is false` (L2505). This is a hard failure with no AWS call.
   - The default is therefore a final snapshot, and the user must name it.

4. **L2509–2510** First `DeleteDBInstance` call. It is a plain call with **no retry wrapper**.

5. **L2512** Check whether the error is `InvalidParameterCombination` with a message containing `disable deletion pro`. If yes, enter the deletion-protection branch (steps 6–8). If not, go to step 9.

6. **L2513** Branch condition, evaluated from `deletion_protection` (schema L255–258) and `apply_immediately` (schema L136–140, default **false**). No AWS call.
   - The branch runs only if `deletion_protection` is unset or false **and** `apply_immediately` is true.
   - If `deletion_protection` is true, the code does **not** switch it off. The original error falls through and fails in step 10.
   - If `apply_immediately` is false, the code does **not** switch it off. The original error falls through and fails in step 10.

7. **L2514–2535** `ModifyDBInstance` with `ApplyImmediately=true` and `DeletionProtection=false`, wrapped in `tfresource.RetryWhen` with timeout `d.Timeout(Update)` (schema default **80 min**, L93).
   - Retried on: `InvalidParameterValue` containing `IAM role ARN value is invalid or` (L2524–2526), and `InvalidDBInstanceState` containing `your request later` (L2528–2531).
   - All other errors: not retried, returned.
   - Retry duration: until the Update timeout expires.
   - **Error reporting bug, L2537–2539:** if the retry fails, the message is built from `err` (the original `DeleteDBInstance` error, L2538) and not from `ierr`. The message shows the wrong cause.

8. **L2541–2543** `waitDBInstanceAvailable(ctx, conn, d.Id(), d.Timeout(Update))` (defined in same file, L3093–3136). It waits for the instance to reach an available status, with the Update timeout. Error: `waiting for RDS DB Instance ... update`.
   - **L2545** Second `DeleteDBInstance` call with the same input. It is a single attempt with **no retry**. Its result overwrites `err`.

9. **L2549–2551** If the error is `DBInstanceNotFoundFault`, return success immediately. The wait in step 11 is skipped.

10. **L2553–2555** If `err` is still non-nil and it is **not** an `InvalidDBInstanceStateFault` containing `is already being deleted`, return `deleting RDS DB Instance (...)`.
    - `is already being deleted` is treated as success and the function continues to step 11.
    - Errors left over from step 5 (deletion protection not switched off) fail here.

11. **L2557–2559** `waitDBInstanceDeleted(ctx, conn, d.Id(), d.Timeout(Delete))` (defined in same file, L3174–3214).
    - Timeout: `delete` timeout, schema default **60 min** (L94).
    - Polls `statusDBInstance` (L3053–3067). A not-found result counts as deleted.
    - Pending statuses are listed in L3185–3199. Poll interval 10 s, initial delay 1 min, continuous target count 3 (defaults set at L3175–3179).
    - Lookup by `d.Id()` (DbiResourceId) goes through `findDBInstanceByID` (defined in same file, L2983–3014). It filters on `dbi-resource-id` and falls back to the identifier if not found.
    - Failure: `waiting for RDS DB Instance ... delete`.

12. **L2561** Return empty diagnostics.

**Treated as success:** `DBInstanceNotFoundFault` (step 9); `InvalidDBInstanceState` containing `is already being deleted` (step 10).

**Retried:** ModifyDBInstance during deletion-protection removal only (step 7; IAM propagation and "your request later"; up to the Update timeout). The first and second `DeleteDBInstance` calls are **not** retried.

**User settings that change it:** `skip_final_snapshot`, `final_snapshot_identifier`, `delete_automated_backups`, `deletion_protection`, `apply_immediately`, `timeouts.delete` (60 min), `timeouts.update` (80 min, used for the deletion-protection steps).

**Import default (L2569–2573):** on import, `skip_final_snapshot` is set to true and `delete_automated_backups` to true. An imported instance is deleted without a final snapshot unless the config changes this.

**The code does NOT:**
- switch off `deletion_protection` when it is set to true (step 6);
- switch off deletion protection when `apply_immediately` is false (step 6);
- retry the first or second `DeleteDBInstance` call on IAM or state errors (steps 4 and 8);
- check or handle read replicas, promote them, or delete them before the source (no code for it in this file);
- take a manual snapshot or change backup retention before deletion;
- stop the instance first;
- check whether `final_snapshot_identifier` already exists;
- report the real cause when the deletion-protection retry fails (L2538 uses `err`).

---

## 2. `aws_lb` / `aws_alb` (elbv2_load_balancer.go, `resourceLoadBalancerDelete`, L836–867)

1. **L838** Create the ELBv2 client. No AWS call.

2. **L840–844** Read `ipam_pools` (schema L278–291) with `GetOk`. If set, call `expandIPAMPools` (defined in same file, L1855–1875) and store `ipv4_ipam_pool_id` in `ipv4IPAMPoolID`. Otherwise it is empty. No AWS call. Used only in step 7.

3. **L846** Log line.

4. **L847–850** `DeleteLoadBalancer` with `LoadBalancerArn=d.Id()`. Single call. **No retry** and **no wait** before or after.

5. **L852–854** Any error, including `LoadBalancerNotFound`, returns `deleting ELBv2 Load Balancer (...)`. **Not-found is not treated as success.**

6. **L856** Create the EC2 client. No AWS call.

7. **L858–860** `waitForALBNetworkInterfacesToDetach(ctx, ec2conn, d.Id(), ipv4IPAMPoolID)` (defined in same file, L1247–1289). This runs for **every** load balancer type; it is not conditional.
   - Errors are **logged as WARN only** (L859) and never returned.
   - Name parsed by `loadBalancerNameFromARN` (L1331–1344).
   - `tfresource.RetryUntilEqual` to 0, with timeout constant **35 min** (L1254). The schema `timeouts.delete` is **not** used.
   - Each poll lists ENIs with attachment owner `amazon-elb` and description `ELB <name>` (`tfec2.FindNetworkInterfacesByAttachmentInstanceOwnerIDAndDescription`, defined elsewhere).
   - If `ipv4IPAMPoolID` is non-empty, for each attached ENI it also polls with `RetryUntilNotFound` (35 min) until the ENI has no IPAM pool allocation in that pool (`tfec2.FindIPAMPoolAllocationsByIPAMPoolIDAndResourceID`, defined elsewhere). An error from this inner wait is returned into the outer callback. Whether that aborts the outer retry early depends on `RetryUntilEqual`, defined elsewhere.

8. **L862–864** `waitForNLBNetworkInterfacesToDetach(ctx, ec2conn, d.Id())` (defined in same file, L1291–1310). Also runs for **every** load balancer type.
   - Errors are logged as WARN only (L863).
   - Owner `amazon-aws`, description `ELB <name>`, timeout **5 min** (L1298), `RetryUntilEqual` to 0.

9. **L866** Return empty diagnostics. The function does **not** wait for the load balancer itself to disappear. There is no `waitLoadBalancerDeleted` in this file.

**Treated as success:** the delete call never tolerates not-found. ENI wait failures are also treated as success (warnings only).

**Retried:** `DeleteLoadBalancer` is not retried. ENI waits retry for 35 min (ALB, plus IPAM per ENI) and 5 min (ENI check run for all types).

**User settings that change it:** `ipam_pools` (decides whether the IPAM allocation wait runs). `load_balancer_type` does not change the path (both ENI waits run for every type). `enable_deletion_protection` (schema L182–186) is not read by the delete function. `timeouts.delete` (schema L70, 10 min) is **not used** by this function.

**The code does NOT:**
- switch off `enable_deletion_protection` (schema L182–186). If it is true, `DeleteLoadBalancer` fails and that error is returned with no retry;
- treat `LoadBalancerNotFound` as success;
- wait for the load balancer to disappear from the API;
- delete access logs, connection logs or health-check log objects in S3;
- use `timeouts.delete` for any wait.

---

## 3. `aws_kms_key` (kms_key.go, `resourceKeyDelete`, L283–316)

1. **L285** Create the KMS client. No AWS call.

2. **L289–291** Build `ScheduleKeyDeletionInput{KeyId: d.Id()}`.

3. **L292–294** If `deletion_window_in_days` (schema L77–81, validated 7–30, **no schema default**) is set via `GetOk`, set `PendingWindowInDays`. If not set, the field is omitted and the AWS API default applies (defined elsewhere). No AWS call.

4. **L296–297** `ScheduleKeyDeletion` call. Single call, **no retry**. This **schedules** deletion; it does not delete the key.

5. **L299–301** `NotFoundException` → return success immediately. No wait.

6. **L303–305** `KMSInvalidStateException` whose message contains `is pending deletion` → return success immediately. No wait.

7. **L307–309** Any other error → `deleting KMS Key (...)`.

8. **L311–313** `waitKeyDeleted(ctx, conn, d.Id())` (defined in same file, L647–665).
   - Timeout: fixed **20 min** (const, L649). The schema has no delete timeout (only `create`, L49–51).
   - Pending states: `Disabled`, `Enabled` (L652). Target: empty.
   - Refresh: `statusKeyState` (L606–620) → `findKeyByID` (L374–393). `findKeyByID` returns a not-found result for `PendingDeletion` and `PendingReplicaDeletion` (L385–390), and `statusKeyState` maps not-found to "gone".
   - **Effect:** the wait ends as soon as the key is in `PendingDeletion` (or gone). It does **not** wait for the key to be destroyed at the end of the window. That happens later, under AWS rules defined elsewhere.
   - Failure: `waiting for KMS Key (...) delete`.

9. **L315** Return empty diagnostics.

**Treated as success:** `NotFoundException` (step 5); `KMSInvalidStateException` containing `is pending deletion` (step 6). The wait also ends on `PendingDeletion` (step 8).

**Retried:** nothing. `ScheduleKeyDeletion` is a single attempt. There is no propagation retry here (the IAM propagation wait exists only for create, L179).

**User settings that change it:** `deletion_window_in_days` (the only setting read by delete). `timeouts` has no delete entry, so the 20 min wait is fixed.

**The code does NOT:**
- disable the key before scheduling deletion (`is_enabled` is not read);
- remove the key policy, aliases, grants or tags;
- use `bypass_policy_lockout_safety_check` (used only in create/update);
- wait for the key to be actually destroyed;
- retry `ScheduleKeyDeletion` on propagation or state errors;
- check for multi-Region replicas before scheduling deletion (no code for it here).

---

## 4. `aws_elasticache_replication_group` (elasticache_replication_group.go, `resourceReplicationGroupDelete`, L1376–1424)

1. **L1378** Create the ElastiCache client. No AWS call.

2. **L1380–1385** Read `global_replication_group_id` (schema L197–215, computed) with `GetOk`. If set, call `disassociateReplicationGroup(ctx, conn, globalID, d.Id(), region, d.Timeout(Delete))` (defined in same file, L1426–1454). Error → return it (L1383–1384). Timeout: schema default **45 min** (L506). Inside the helper:
   - **L1427–1431** `DisassociateGlobalReplicationGroup` with the global ID, the replication group ID and the region from `meta`.
   - **L1433–1435** Retried with `RetryWhenIsA[InvalidGlobalReplicationGroupStateFault]` for the full delete timeout (45 min). Other errors are not retried.
   - **L1437–1439** `GlobalReplicationGroupNotFoundFault` → return nil. The detach wait is skipped.
   - **L1441–1443** `InvalidParameterValueException` whose message contains `is not associated with Global Replication Group` → return nil. The detach wait is skipped.
   - **L1445–1447** Other errors → error.
   - **L1449–1451** `waitGlobalReplicationGroupMemberDetached(...)` (defined elsewhere), with the same timeout. Error → error.

3. **L1387–1389** Build `DeleteReplicationGroupInput{ReplicationGroupId: d.Id()}`.

4. **L1391–1393** If `final_snapshot_identifier` (schema L193–196) is set, set `FinalSnapshotIdentifier`. If not set, there is **no final snapshot**. There is no skip flag. This is the opposite default from RDS.

5. **L1398–1403** `DeleteReplicationGroup` through `tfresource.RetryWhenIsA[InvalidReplicationGroupStateFault]`, with a **fixed 10 min** timeout (const, L1398–1399), not the schema timeout.
   - Retries only that fault. The comment (L1395–1397) gives cache clusters creating or deleting, or a snapshot in progress, as the cause.
   - Other errors: returned immediately.

6. **L1405–1407** `ReplicationGroupNotFoundFault` → no error and **no wait**. Execution continues at step 8.

7. **L1408–1412** Other error → `deleting ElastiCache Replication Group (...)`.
   - No error (`default` branch): `waitReplicationGroupDeleted(ctx, conn, d.Id(), d.Timeout(Delete))` (defined in same file, L1707–1728).
   - Timeout: **45 min** (schema default, L506). Poll delay 30 s, min poll 10 s.
   - Pending: `creating`, `available`, `deleting` (L1708–1713). Target: empty.
   - Refresh: `statusReplicationGroup` (L1659–1673). Not-found → gone. Helper `findReplicationGroupByID` (L1613–1619) → `findReplicationGroup` (L1621–1629) → `findReplicationGroups` (L1631–1657), where not-found is mapped to `retry.NotFoundError` (L1639–1643).
   - Failure: `waiting for ElastiCache Replication Group (...) delete`.

8. **L1415–1421** If the replication group had `global_replication_group_id` set **and** `parameter_group_name` (schema L360–364) is non-empty, call `deleteParameterGroup(ctx, conn, name)` (defined elsewhere). Error → return it.
   - Runs after the wait, and also when step 6 found the group already gone.
   - Parameter groups are not deleted for non-global members.

9. **L1423** Return empty diagnostics.

**Treated as success:** `ReplicationGroupNotFoundFault` (step 6), skipping the wait. In disassociate: `GlobalReplicationGroupNotFoundFault` and the message `is not associated with Global Replication Group`.

**Retried:** `DeleteReplicationGroup` on `InvalidReplicationGroupStateFault` for 10 min (step 5). `DisassociateGlobalReplicationGroup` on `InvalidGlobalReplicationGroupStateFault` for 45 min (step 2).

**User settings that change it:** `global_replication_group_id` (decides the disassociate step and the parameter-group cleanup), `final_snapshot_identifier` (decides whether a final snapshot is taken), `parameter_group_name` (deleted only for global members), `timeouts.delete` (45 min, used for disassociate and the final wait; the 10 min retry in step 5 is fixed).

**The code does NOT:**
- take a final snapshot unless `final_snapshot_identifier` is set (there is no skip flag, so the default is no snapshot);
- delete automated backups or change snapshot retention before deletion;
- delete the subnet group, security groups, user groups or the parameter group for a non-global group;
- handle `auth_token` or `user_group_ids` on delete (no code for them in this function);
- special-case the `deleting` status (this is done in Read, L811–815, not in Delete);
- handle a replication-group-not-found error inside the disassociate helper (only the global-group-not-found and "is not associated" cases are tolerated; anything else is returned).
