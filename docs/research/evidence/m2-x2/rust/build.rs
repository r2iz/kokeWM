fn main() -> std::io::Result<()> {
    let proto = "../proto/kokewm/policy/v1/policy.proto";
    println!("cargo:rerun-if-changed={proto}");
    prost_build::compile_protos(&[proto], &["../proto"])
}
