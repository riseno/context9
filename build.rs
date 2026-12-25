fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/schema");

    // The migrations `migrations!` compiles in, named as it names them, for `/ready` to tell a
    // pending one: the framework keeps their names private.
    let migrations: Vec<String> = std::fs::read_dir("database/migrations")
        .expect("the migrations directory")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_stem()?.to_str()?;
            (path.extension()? == "rs" && !name.starts_with('.')).then(|| name.to_owned())
        })
        .collect();
    println!("cargo::rustc-env=CONTEXT9_MIGRATIONS={}", migrations.join(","));
}
