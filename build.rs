fn main() {
    println!("cargo:rerun-if-changed=assets/icons/koe-tts-panel.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/koe-tts-panel.ico");
        res.set("ProductName", "Koe TTS Panel");
        res.set(
            "FileDescription",
            "Koe TTS Panel - Portable Offline Multilingual TTS Panel & Server",
        );
        if let Err(e) = res.compile() {
            panic!("failed to embed Windows icon resource: {e}");
        }
    }
}
