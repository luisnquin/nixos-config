mod boxes;
mod creds;
mod inner;
mod mic;
mod mitm;
mod policy;
mod proxy;
mod sandbox;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const USAGE: &str = "usage:
  kennel [--] CMD [ARGS...]     run CMD in a new box
  kennel resume ID [CMD ARGS]   reopen a kept box, with its last command by default
  kennel ls                     list boxes
  kennel rm ID...|--all         delete boxes";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("__inner") if args.len() >= 3 => inner::run(&args[1], &args[2..]),
        _ => cli(&args).unwrap_or_else(|e| {
            eprintln!("kennel: {e}");
            125
        }),
    };
    std::process::exit(code);
}

fn cli(args: &[String]) -> Res<i32> {
    let home = policy::clean(&std::env::var("HOME")?);
    let root = boxes::root(&home);
    match args.first().map(String::as_str) {
        None | Some("-h" | "--help") => {
            eprintln!("{USAGE}");
            Ok(2)
        }
        Some("ls") => {
            boxes::print(&root);
            Ok(0)
        }
        Some("rm") => boxes::remove(&root, &args[1..]).map(|()| 0),
        Some("resume") => resume(&home, &root, &args[1..]),
        Some(_) => fresh(
            &home,
            &root,
            args.strip_prefix(&["--".to_string()]).unwrap_or(args),
        ),
    }
}

fn resume(home: &std::path::Path, root: &std::path::Path, args: &[String]) -> Res<i32> {
    let id = args.first().ok_or(USAGE)?;
    let config = policy::Config::load(home)?;
    let e = boxes::Entry::open(root, id)?;
    let argv = match &args[1..] {
        [] => e.meta.argv.clone(),
        rest => rest.to_vec(),
    };
    launch(&config, home, e, argv)
}

fn fresh(home: &std::path::Path, root: &std::path::Path, argv: &[String]) -> Res<i32> {
    if argv.is_empty() {
        return Err(USAGE.into());
    }
    let config = policy::Config::load(home)?;
    boxes::reap(root);
    let e = boxes::Entry::create(root, argv.to_vec(), std::env::current_dir()?)?;
    launch(&config, home, e, argv.to_vec())
}

fn launch(
    config: &policy::Config,
    home: &std::path::Path,
    e: boxes::Entry,
    argv: Vec<String>,
) -> Res<i32> {
    let policy = config.pick(&argv[0]);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let out = rt.block_on(async {
        let out = sandbox::run(policy, &argv, home, &e).await;
        e.finish(out.is_ok()).await;
        out
    });
    rt.shutdown_background();
    out
}
