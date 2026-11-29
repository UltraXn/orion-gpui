fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=orion.rc");
        println!("cargo:rerun-if-changed=../../docs/brand/kit/pinwheel/favicon.ico");
        embed_resource::compile_for("orion.rc", ["orion-app"], embed_resource::NONE)
            .manifest_required()
            .expect("embed the Windows application icon");
    }
}
