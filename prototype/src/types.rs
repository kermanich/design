//! A3 + A8: can one generic engine plan from the cloud's own type models, and what do 1,957 types cost in memory?
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const RO: u8 = 1; pub const CREATE: u8 = 2; pub const COND: u8 = 4; pub const WO: u8 = 8; pub const XFORM: u8 = 16; pub const NESTED_CREATE: u8 = 32;
/// What the engine needs at run time. Strings are interned; everything else is flags.
pub struct Prop { pub name: u32, pub flags: u8 }
pub struct Type { pub name: u32, pub props: Vec<Prop>, pub chosen_name: bool, pub tag_on_create: bool, pub update: bool, pub handlers: bool, pub list: bool }
#[derive(Default)]
pub struct Registry { pub strs: Vec<Box<str>>, pub idx: HashMap<Box<str>, u32>, pub types: Vec<Type> }
impl Registry {
    fn s(&mut self, s: &str) -> u32 { if let Some(i) = self.idx.get(s) { return *i; } let i = self.strs.len() as u32; self.strs.push(s.into()); self.idx.insert(s.into(), i); i }
    pub fn load(dir: &str) -> (Registry, usize) {
        let mut r = Registry::default(); let mut bytes = 0;
        let mut fs: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect(); fs.sort();
        for f in fs { let t = std::fs::read(&f).unwrap(); bytes += t.len(); let v: Value = serde_json::from_slice(&t).unwrap(); r.add(&v); }
        (r, bytes)
    }
    fn add(&mut self, v: &Value) {
        let top = |k: &str| -> (BTreeSet<String>, BTreeSet<String>) { // whole property, only something nested
            let (mut a, mut b) = (BTreeSet::new(), BTreeSet::new());
            for p in v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str()) { let p = p.trim_start_matches("/properties/"); match p.split_once('/') { None => { a.insert(p.to_string()); } Some((h, _)) => { b.insert(h.to_string()); } } }
            (a, b) };
        let (ro, _) = top("readOnlyProperties"); let (co, nco) = top("createOnlyProperties"); let (cc, _) = top("conditionalCreateOnlyProperties"); let (wo, _) = top("writeOnlyProperties");
        let xf: BTreeSet<String> = v["propertyTransform"].as_object().into_iter().flatten().map(|(k, _)| k.trim_start_matches("/properties/").split('/').next().unwrap().to_string()).collect();
        let props = v["properties"].as_object().unwrap().keys().map(|k| { let mut f = 0;
            for (s, b) in [(&ro, RO), (&co, CREATE), (&cc, COND), (&wo, WO), (&xf, XFORM), (&nco, NESTED_CREATE)] { if s.contains(k) { f |= b; } } Prop { name: self.s(k), flags: f } }).collect();
        let h = &v["handlers"]; let pid: Vec<&str> = v["primaryIdentifier"].as_array().unwrap().iter().filter_map(|x| x.as_str()).map(|p| p.trim_start_matches("/properties/")).collect();
        let t = Type { name: self.s(v["typeName"].as_str().unwrap()), props, chosen_name: pid.iter().all(|p| !ro.contains(*p)),
            tag_on_create: v["tagging"]["tagOnCreate"].as_bool().unwrap_or(false), update: h["update"].is_object(), handlers: h["create"].is_object(), list: h["list"].is_object() };
        self.types.push(t);
    }
    pub fn n(&self, i: u32) -> &str { &self.strs[i as usize] }
}
pub fn rss_mib() -> f64 { let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap(); String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().unwrap_or(0.0) / 1024.0 }

pub fn snake(s: &str) -> String {
    let c: Vec<char> = s.chars().collect(); let mut o = String::new();
    for i in 0..c.len() { if c[i].is_uppercase() && i > 0 && (c[i - 1].is_lowercase() || c[i - 1].is_ascii_digit() || (i + 1 < c.len() && c[i + 1].is_lowercase() && c[i - 1].is_uppercase())) { o.push('_'); } o.extend(c[i].to_lowercase()); } o
}

pub fn main(dir: &str, forcenew: &str, stateful: &str) {
    let r0 = rss_mib(); let t = std::time::Instant::now(); let (reg, bytes) = Registry::load(dir); let dt = t.elapsed(); let r1 = rss_mib();
    let n = reg.types.len();
    println!("types {n}, schema files {:.1} MiB, loaded in {:?}, compact registry costs {:.1} MiB RSS ({:.1} KiB per type)", bytes as f64 / 1048576.0, dt, r1 - r0, (r1 - r0) * 1024.0 / n as f64);
    if std::env::var("RAW").is_ok() { let all: Vec<Value> = std::fs::read_dir(dir).unwrap().map(|e| serde_json::from_slice(&std::fs::read(e.unwrap().path()).unwrap()).unwrap()).collect(); println!("same types as raw JSON trees: {:.1} MiB RSS ({} docs)", rss_mib() - r1, all.len()); }
    let usable: Vec<&Type> = reg.types.iter().filter(|t| t.handlers).collect(); let u = usable.len();
    let pc = |x: usize, y: usize| format!("{x} ({:.0}%)", 100.0 * x as f64 / y as f64);
    println!("\nusable through the generic API: {}", pc(u, n));
    let named = usable.iter().filter(|t| t.chosen_name).count(); let tagged = usable.iter().filter(|t| !t.chosen_name && t.tag_on_create).count(); let bare = u - named - tagged;
    println!("create safety without a token: we choose the identifier {}, only tags {}, neither {}", pc(named, u), pc(tagged, u), pc(bare, u));
    println!("no update call {}, no list call {}", pc(usable.iter().filter(|t| !t.update).count(), u), pc(usable.iter().filter(|t| !t.list).count(), u));
    let mut c = BTreeMap::<&str, usize>::new(); let mut tot = 0; let mut t_cond = 0; let mut t_wo = 0;
    for t in &usable { let mut cond = false; let mut wo = false;
        for p in &t.props { if p.flags & RO != 0 && p.flags & CREATE == 0 { continue; } tot += 1;
            if p.flags & WO != 0 { wo = true; *c.entry("cannot be read back, so drift is invisible").or_default() += 1; }
            let k = if p.flags & CREATE != 0 { "exact: replace" } else if p.flags & COND != 0 { cond = true; "estimated: may replace" } else if p.flags & NESTED_CREATE != 0 { "depends on nested field" } else if !t.update { "no update call, yet not marked as replace" } else { "exact: update in place" };
            *c.entry(k).or_default() += 1; if p.flags & XFORM != 0 { *c.entry("cloud rewrites the value").or_default() += 1; } }
        t_cond += cond as usize; t_wo += wo as usize; }
    println!("\nsettable top-level properties: {tot}"); for (k, v) in &c { println!("  {k:<45} {}", pc(*v, tot)); }
    println!("types with at least one 'may replace': {}, with an unreadable field: {}", pc(t_cond, u), pc(t_wo, u));

    let st: Value = serde_json::from_slice(&std::fs::read(stateful).unwrap()).unwrap(); let st: BTreeSet<&str> = st["ResourceTypes"].as_object().unwrap().keys().map(|s| s.as_str()).collect();
    println!("\ncfn-lint's hand-kept list of types that hold data: {}. The schemas themselves mark none.", pc(reg.types.iter().filter(|t| st.contains(reg.n(t.name))).count(), n));
    let sc = |name: &str| reg.types.iter().find(|t| reg.n(t.name) == name).map(|t| t.props.iter().filter(|p| p.flags & COND != 0).map(|p| reg.n(p.name)).collect::<Vec<_>>());
    println!("AWS::RDS::DBInstance may-replace fields: {:?}", sc("AWS::RDS::DBInstance").unwrap());

    // Compare with what the Terraform provider does.
    let manual: HashMap<&str, &str> = [("aws_db_instance", "AWS::RDS::DBInstance"), ("aws_rds_cluster", "AWS::RDS::DBCluster"), ("aws_instance", "AWS::EC2::Instance"), ("aws_s3_bucket", "AWS::S3::Bucket"), ("aws_lb", "AWS::ElasticLoadBalancingV2::LoadBalancer"), ("aws_lb_target_group", "AWS::ElasticLoadBalancingV2::TargetGroup"), ("aws_lb_listener", "AWS::ElasticLoadBalancingV2::Listener"), ("aws_sns_topic", "AWS::SNS::Topic"), ("aws_sqs_queue", "AWS::SQS::Queue"), ("aws_cloudwatch_log_group", "AWS::Logs::LogGroup"), ("aws_autoscaling_group", "AWS::AutoScaling::AutoScalingGroup"), ("aws_ebs_volume", "AWS::EC2::Volume"), ("aws_db_subnet_group", "AWS::RDS::DBSubnetGroup"), ("aws_db_parameter_group", "AWS::RDS::DBParameterGroup"), ("aws_dynamodb_table", "AWS::DynamoDB::Table"), ("aws_elasticache_replication_group", "AWS::ElastiCache::ReplicationGroup")].into();
    let mut by = HashMap::<String, usize>::new();
    for (i, t) in reg.types.iter().enumerate() { let p: Vec<&str> = reg.n(t.name).split("::").collect(); let (s, r) = (snake(p[1]).replace('_', ""), snake(p[2])); by.insert(format!("aws_{s}_{r}"), i); if p[1] == "EC2" { by.insert(format!("aws_{r}"), i); } }
    let (mut types, mut same, mut tf_only, mut cf_only, mut cond) = (0, 0, vec![], vec![], 0); let mut tfa = 0; let mut ct = 0;
    for l in std::fs::read_to_string(forcenew).unwrap().lines() { let v: Value = serde_json::from_str(l).unwrap(); let tn = v["Name"].as_str().unwrap();
        let i = match manual.get(tn) { Some(c) => reg.types.iter().position(|t| reg.n(t.name) == *c), None => by.get(tn).copied() }; let Some(i) = i else { continue }; let t = &reg.types[i]; if !t.handlers { continue; } types += 1;
        let props: HashMap<String, &Prop> = t.props.iter().map(|p| (snake(reg.n(p.name)), p)).collect();
        for (a, x) in v["Args"].as_object().unwrap() { if !x["Settable"].as_bool().unwrap() || a == "region" || a.starts_with("tags") { continue; } tfa += 1; let Some(p) = props.get(a) else { continue }; ct += 1; if p.flags & RO != 0 && p.flags & CREATE == 0 { continue; }
            let tf = x["Force"].as_bool().unwrap(); let cf = p.flags & CREATE != 0;
            if p.flags & COND != 0 { cond += 1; } else if tf == cf { same += 1; } else if tf { tf_only.push(format!("{tn}.{a}")); } else { cf_only.push(format!("{tn}.{a}")); } } }
    let cmp = same + tf_only.len() + cf_only.len() + cond;
    println!("\nreplacement rules, cloud model against the Terraform provider: {types} matched types, {tfa} provider arguments, {ct} matched by name, {cmp} compared");
    println!("  same answer {}\n  cloud model says 'depends' {}\n  only Terraform replaces {}\n  only the cloud model replaces {}", pc(same, cmp), pc(cond, cmp), pc(tf_only.len(), cmp), pc(cf_only.len(), cmp));
    let show = |v: &Vec<String>| { let k = (v.len() / 14).max(1); v.iter().step_by(k).take(14).cloned().collect::<Vec<_>>().join(", ") };
    println!("  sample, only Terraform: {}\n  sample, only cloud model: {}", show(&tf_only), show(&cf_only));
}
