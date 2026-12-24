use std::env;

const RESOURCE_FILE: &str = "windows/raktar.rc";
const ICON_FILE: &str = "windows/raktar.ico";
const BINARY_NAME: &str = "raktar";

fn main() {
    println!("cargo:rerun-if-changed={RESOURCE_FILE}");
    println!("cargo:rerun-if-changed={ICON_FILE}");
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let parameters = version_parameters(&version);
    let result = embed_resource::compile_for(RESOURCE_FILE, [BINARY_NAME], parameters);
    if let Err(error) = result.manifest_optional() {
        eprintln!("could not compile the Windows resource: {error}");
        std::process::exit(1);
    }
}

fn version_parameters(version: &str) -> Vec<String> {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.').map(|part| part.parse::<u16>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    let build = parts.next().unwrap_or(0);
    vec![
        format!("RAKTAR_VERSION_MAJOR={major}"),
        format!("RAKTAR_VERSION_MINOR={minor}"),
        format!("RAKTAR_VERSION_PATCH={patch}"),
        format!("RAKTAR_VERSION_BUILD={build}"),
        format!("RAKTAR_VERSION_TEXT=\"{version}\""),
    ]
}
