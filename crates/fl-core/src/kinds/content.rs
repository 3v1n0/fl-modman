//! The `content/` folder of a Sider layout → `@sider/content/`, verbatim.

use super::*;

pub struct Content;

impl ModKind for Content {
    /// Never detected: import takes it by its place beside `modules/` or `livecpk/`.
    fn detect(&self, _: &Listing) -> u8 {
        0
    }

    fn contribute(&self, root: &Root) -> Contribution {
        folder(root, "content", "@sider/content/", |_| Ok(()))
    }

    fn describe(&self) -> &'static str {
        "Content"
    }
}
