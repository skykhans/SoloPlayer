fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/solo-player.rc");
        println!("cargo:rerun-if-changed=assets/solo-player.ico");
        embed_resource::compile("assets/solo-player.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile Solo Player resources");
    }
}
