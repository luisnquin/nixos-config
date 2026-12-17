mod creds;
mod inner;
mod mitm;
mod policy;
mod proxy;
mod sandbox;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("__inner") if args.len() >= 4 => inner::run(&args[2], &args[3..]),
        Some("--policy") if args.len() >= 3 => {
            let rest = &args[3..];
            let rest = rest.strip_prefix(&["--".to_string()]).unwrap_or(rest);
            host(&args[2], rest).unwrap_or_else(|e| {
                eprintln!("kennel: {e}");
                125
            })
        }
        _ => {
            eprintln!("usage: kennel --policy FILE [-- ARGS...]");
            2
        }
    };
    std::process::exit(code);
}

fn host(policy: &str, extra: &[String]) -> Res<i32> {
    let policy = policy::Policy::load(policy)?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(sandbox::run(policy, extra))
}
