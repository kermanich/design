//! A9: how much of a real Helm chart survives without a Kubernetes API? Input is `helm template` output.
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
const WORK: [&str; 5] = ["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"];
const PLAIN: [&str; 8] = ["Service", "ConfigMap", "PersistentVolumeClaim", "Ingress", "HorizontalPodAutoscaler", "PodDisruptionBudget", "NetworkPolicy", "ServiceAccount"];
const POD_OK: [&str; 14] = ["containers", "initContainers", "volumes", "serviceAccountName", "serviceAccount", "securityContext", "terminationGracePeriodSeconds", "nodeSelector", "affinity", "tolerations", "topologySpreadConstraints", "restartPolicy", "imagePullSecrets", "automountServiceAccountToken"];
const CON_OK: [&str; 16] = ["name", "image", "imagePullPolicy", "command", "args", "env", "envFrom", "ports", "resources", "volumeMounts", "livenessProbe", "readinessProbe", "startupProbe", "securityContext", "lifecycle", "workingDir"];
fn arr(v: &Value) -> impl Iterator<Item = &Value> { v.as_array().into_iter().flatten() }
fn keys(v: &Value) -> impl Iterator<Item = &String> { v.as_object().into_iter().flatten().map(|x| x.0) }

pub fn main(dir: &str) {
    let mut fs: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_str().unwrap().ends_with(".1.yaml")).collect(); fs.sort();
    let mut gaps = BTreeMap::<String, BTreeSet<String>>::new(); let (mut clean, mut part, mut no) = (vec![], vec![], vec![]);
    println!("{:<24}{:>5}{:>10}{:>10}{:>9}{:>6}{:>9}{:>8}  verdict", "chart", "docs", "workloads", "need API", "secrets", "CRDs", "custom", "hooks");
    for f in fs {
        let name = f.file_name().unwrap().to_str().unwrap().trim_end_matches(".1.yaml").to_string(); let text = std::fs::read_to_string(&f).unwrap();
        let docs: Vec<Value> = serde_yaml_ng::Deserializer::from_str(&text).filter_map(|d| Value::deserialize(d).ok()).filter(|v| v["kind"].is_string()).collect();
        let k = |v: &Value| v["kind"].as_str().unwrap().to_string(); let nm = |v: &Value| v["metadata"]["name"].as_str().unwrap_or("").to_string();
        // who may call the Kubernetes API: service accounts bound to a role that has any rule
        let roles: BTreeSet<(String, String)> = docs.iter().filter(|d| k(d).ends_with("Role") && arr(&d["rules"]).next().is_some()).map(|d| (k(d), nm(d))).collect();
        let bound: BTreeSet<String> = docs.iter().filter(|d| k(d).ends_with("RoleBinding")).filter(|d| { let r = (d["roleRef"]["kind"].as_str().unwrap_or("").to_string(), d["roleRef"]["name"].as_str().unwrap_or("").to_string()); roles.contains(&r) || !docs.iter().any(|x| nm(x) == r.1) }).flat_map(|d| arr(&d["subjects"]).filter_map(|s| s["name"].as_str().map(String::from)).collect::<Vec<_>>()).collect();
        let (mut work, mut api, mut sec, mut crd, mut custom, mut hooks, mut out) = (0, vec![], 0, 0, 0, 0, vec![]); let mut g = |s: &str| { gaps.entry(s.into()).or_default().insert(name.clone()); };
        for d in &docs { let kd = k(d); let hook = keys(&d["metadata"]["annotations"]).any(|a| a == "helm.sh/hook"); let test = d["metadata"]["annotations"]["helm.sh/hook"].as_str().is_some_and(|h| h.starts_with("test")); if test { continue; } if hook { hooks += 1; g("install and upgrade hooks (order of jobs)"); }
            if WORK.contains(&kd.as_str()) { work += 1; let pod = match kd.as_str() { "CronJob" => &d["spec"]["jobTemplate"]["spec"]["template"]["spec"], _ => &d["spec"]["template"]["spec"] };
                let sa = pod["serviceAccountName"].as_str().unwrap_or("default"); if bound.contains(sa) { api.push(nm(d)); }
                for x in keys(pod) { if !POD_OK.contains(&x.as_str()) { g(&format!("pod setting {x}")); } }
                for c in arr(&pod["containers"]).chain(arr(&pod["initContainers"])) { for x in keys(c) { if !CON_OK.contains(&x.as_str()) { g(&format!("container setting {x}")); } }
                    for e in arr(&c["env"]) { if let Some(p) = e["valueFrom"]["fieldRef"]["fieldPath"].as_str() { g(&format!("own identity as a variable ({})", p.split('[').next().unwrap())); } if e["valueFrom"]["resourceFieldRef"].is_object() { g("own limits as a variable"); } } }
                for v in arr(&pod["volumes"]) { for x in keys(v) { if !["name", "configMap", "secret", "emptyDir", "persistentVolumeClaim", "projected"].contains(&x.as_str()) { g(&format!("volume type {x}")); } } }
                if kd == "StatefulSet" { g("stable names and ordered start (StatefulSet)"); } if kd == "DaemonSet" { g("one copy per node (DaemonSet)"); }
                out.push(json!({"kind": "Service", "name": nm(d), "spec": {"copies": d["spec"]["replicas"].as_u64().unwrap_or(1), "containers": pod["containers"], "volumes": pod["volumes"]}})); }
            else if PLAIN.contains(&kd.as_str()) { out.push(json!({"kind": kd, "name": nm(d)})); }
            else if kd == "Secret" { sec += 1; out.push(json!({"kind": "SecretRef", "name": nm(d)})); }
            else if kd == "CustomResourceDefinition" { crd += 1; } else if kd.contains("Role") { } else if kd.contains("Webhook") || kd == "APIService" { custom += 1; g("registers itself inside the Kubernetes API (webhook or APIService)"); }
            else if ["PriorityClass", "IngressClass", "StorageClass", "Namespace", "ResourceQuota", "LimitRange", "PersistentVolume", "Pod", "List", "Endpoints"].contains(&kd.as_str()) { g(&format!("cluster object {kd}")); } else { custom += 1; g("custom resources for somebody else's operator"); } }
        if text.contains(".svc.cluster.local") || text.contains(".svc:") || text.contains(".svc\"") || text.contains(".svc/") { g("Kubernetes DNS names written into settings"); }
        let v = if api.is_empty() && crd == 0 { clean.push(name.clone()); "translates" } else if api.len() < work && work > 0 { part.push(name.clone()); "partly" } else { no.push(name.clone()); "needs Kubernetes" };
        println!("{name:<24}{:>5}{work:>10}{:>10}{sec:>9}{crd:>6}{custom:>9}{hooks:>8}  {v}{}", docs.len(), api.len(), if api.is_empty() { String::new() } else { format!(": {}", api.iter().take(4).map(|s| s.trim_start_matches("demo-")).collect::<Vec<_>>().join(", ")) });
    }
    println!("\ntranslates {}: {}\npartly {}: {}\nneeds Kubernetes {}: {}\n\nwhat a translation has to support (number of charts):", clean.len(), clean.join(", "), part.len(), part.join(", "), no.len(), no.join(", "));
    let mut v: Vec<_> = gaps.into_iter().collect(); v.sort_by_key(|x| std::cmp::Reverse(x.1.len())); for (k, s) in v { println!("  {:>2}  {k}", s.len()); }
}
