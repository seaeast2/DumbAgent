fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/dumbagent.rc");
        println!("cargo:rerun-if-changed=assets/dumbagent.ico");
        embed_resource::compile(
            "assets/dumbagent.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("could not embed the DumbAgent icon");
    }
}
