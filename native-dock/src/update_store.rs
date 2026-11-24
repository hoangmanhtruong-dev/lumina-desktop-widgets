//! Microsoft Store edition: the packaged app is updated only by the Store.
//! This stub replaces `update.rs` (built with `--features store`), so no
//! downloader, GitHub endpoint or self-replacing helper exists in the binary.
use std::path::Path;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub digest: String,
}

pub fn portable(_root: &Path) -> bool {
    false
}
pub fn installed_version(_root: &Path) -> String {
    env!("CARGO_PKG_VERSION").into()
}
pub fn check(_root: &Path) -> Result<Option<Release>> {
    Err("Updates are managed by Microsoft Store".into())
}
pub fn stage(_root: &Path, _release: &Release) -> Result<()> {
    Err("Updates are managed by Microsoft Store".into())
}
pub fn pending(_root: &Path) -> bool {
    false
}
pub fn restart(_root: &Path) -> Result<()> {
    Err("Updates are managed by Microsoft Store".into())
}
pub unsafe fn open_releases() {}
pub unsafe fn open_download(_url: &str) {}
pub fn dispatch() -> bool {
    false
}
