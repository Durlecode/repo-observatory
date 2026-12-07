fn main() {
    #[cfg(all(feature = "desktop", not(target_os = "linux")))]
    tauri_build::build();
    #[cfg(all(not(feature = "desktop"), not(target_os = "linux")))]
    {
        let _ = tauri_build::Attributes::new;
    }
}
