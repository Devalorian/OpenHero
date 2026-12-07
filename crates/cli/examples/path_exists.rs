//! Which of the paths read from stdin (one a line) the install holds: to
//! find a file by trying the names it could have.
//!
//! cargo run --release -p cli --example path_exists < paths.txt

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let path = line.trim();
        if !path.is_empty() && install.locate(path).is_some() {
            println!("{path}");
        }
    }
}
