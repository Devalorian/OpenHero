//! Every row of the conversation camera table (`cnvcameratable`).
use swtor_world::catalog::PrototypeCatalog;

fn rows(v: &fmt_swtor::gom::fields::Value, out: &mut Vec<String>) {
    use fmt_swtor::gom::fields::Value;
    match v {
        Value::List(items) => {
            let s: Vec<String> = items
                .iter()
                .filter_map(|i| match i {
                    Value::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            if s.len() >= 2 && s.len() == items.len() {
                out.push(s.join(" | "));
            } else {
                for i in items {
                    rows(i, out);
                }
            }
        }
        Value::Object(f) => {
            for x in f {
                rows(&x.value, out)
            }
        }
        Value::Map(e) => {
            for (_, x) in e {
                rows(x, out)
            }
        }
        _ => {}
    }
}

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let catalog = PrototypeCatalog::new(&install);
    let fields = catalog
        .fields_by_name(&install, "cnvcameratable")
        .expect("table");
    let mut out = Vec::new();
    for f in &fields.fields {
        rows(&f.value, &mut out);
    }
    for r in out {
        println!("{r}");
    }
}
