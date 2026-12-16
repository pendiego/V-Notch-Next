//! The terms-of-service page's state: the bundled Markdown for the active language, the reading
//! gate that unlocks the agreement, and the agreement itself. The window draws the document.

use std::cell::{Cell, RefCell};

use super::markdown::{self, Block};

const TERMS_EN: &str = include_str!("../../../../../docs/TERMS_OF_SERVICE.md");
const TERMS_VI: &str = include_str!("../../../../../docs/TERMS_OF_SERVICE_VI.md");
const TERMS_PT: &str = include_str!("../../../../../docs/TERMS_OF_SERVICE_PT.md");

/// Where the terms page keeps its document, reading progress and agreement.
pub struct Terms {
    loaded: RefCell<String>,
    blocks: RefCell<Vec<Block>>,
    read: Cell<bool>,
    agree: Cell<bool>,
}

impl Terms {
    /// The page with the document for `language` loaded.
    #[must_use]
    pub fn new(language: &str) -> Self {
        let terms = Self {
            loaded: RefCell::new(String::new()),
            blocks: RefCell::new(Vec::new()),
            read: Cell::new(false),
            agree: Cell::new(false),
        };
        terms.sync(language);
        terms
    }

    /// Loads the document for `language` when it differs from the loaded one; a new document
    /// starts unread, as the C# page does.
    pub fn sync(&self, language: &str) {
        if *self.loaded.borrow() == language {
            return;
        }
        let source = if language.eq_ignore_ascii_case("vi") {
            TERMS_VI
        } else if language.eq_ignore_ascii_case("pt") {
            TERMS_PT
        } else {
            TERMS_EN
        };
        *self.blocks.borrow_mut() = markdown::parse(source);
        language.clone_into(&mut self.loaded.borrow_mut());
        self.read.set(false);
        self.agree.set(false);
    }

    /// Whether the agreement is given: the document was read to the end and the box is checked.
    #[must_use]
    pub fn can_continue(&self) -> bool {
        self.read.get() && self.agree.get()
    }

    /// Toggles the agreement once the document was read; before that the box is disabled.
    pub fn toggle_agree(&self) {
        if self.read.get() {
            self.agree.set(!self.agree.get());
        }
    }

    /// Marks the document read once the window reports the end was reached, and checks the box
    /// then, as the C# page does. Does nothing once read.
    pub fn mark_read(&self) {
        if !self.read.get() {
            self.read.set(true);
            self.agree.set(true);
        }
    }

    /// The blocks of the loaded document, in order.
    #[must_use]
    pub fn blocks(&self) -> Vec<Block> {
        self.blocks.borrow().clone()
    }

    /// Whether the document was read to the end.
    #[must_use]
    pub fn read(&self) -> bool {
        self.read.get()
    }

    /// Whether the agreement checkbox is ticked.
    #[must_use]
    pub fn agreed(&self) -> bool {
        self.agree.get()
    }
}
