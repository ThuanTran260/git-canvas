//! What the cards show, from what the loader has.

use super::super::card_source::SectionText;
use super::{Key, Loader, Prose};

impl Loader {
    /// What a card shows of an item. What is not at hand counts as on its way: whoever puts an
    /// item on a card calls `need` for it.
    pub fn section(&self, key: &Key) -> SectionText {
        let prose = match key {
            Key::File(repo, sha, path) => {
                let detail = self.detail(repo, sha);
                let mut files = detail.iter().flat_map(|detail| &detail.files);
                if let Some(file) = files.find(|file| *file.path == **path) {
                    let merge = detail.as_ref().is_some_and(|detail| detail.merge);
                    let show = if merge { SectionText::Merged } else { SectionText::Diff };
                    return show(file.clone());
                }
                let commit = Key::Commit(repo.clone(), sha.clone());
                self.on_its_way(&commit).or(detail.map(|_| Prose::Gone))
            }
            _ => self.prose(key),
        };
        match prose {
            None | Some(Prose::Loading) => SectionText::Loading,
            Some(Prose::Failed(message)) => SectionText::Failed { message },
            Some(Prose::Gone) => SectionText::Gone,
            Some(Prose::Text { title, body, url }) => {
                SectionText::Prose { title, text: body.into(), url }
            }
        }
    }
}
