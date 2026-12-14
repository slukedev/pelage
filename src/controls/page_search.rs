use std::rc::Rc;

use gpui::{App, SharedString, Window};

pub(crate) type SearchHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// One search result: a list row under its group's heading.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SearchResult {
    pub(crate) id: SharedString,
    pub(crate) title: SharedString,
    pub(crate) detail: Option<SharedString>,
    pub(crate) symbol: Option<SharedString>,
    pub(crate) group: Option<SharedString>,
}

pub fn search_result(id: impl Into<SharedString>, title: impl Into<SharedString>) -> SearchResult {
    SearchResult {
        id: id.into(),
        title: title.into(),
        detail: None,
        symbol: None,
        group: None,
    }
}

impl SearchResult {
    /// One grey line under the title.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn symbol(mut self, symbol: impl Into<SharedString>) -> Self {
        self.symbol = Some(symbol.into());
        self
    }

    /// The heading results are grouped under, in the order groups first appear.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }
}

/// The page's search: on Android a search bar that expands into a search view, full screen
/// under 600 dp and docked from there. The app owns the query and filters; the view shows
/// `results` while there is a query and `suggestions` (recent searches) while there is none.
// Read by the realizers that show page chrome; others ignore it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone)]
pub struct PageSearch {
    pub(crate) placeholder: SharedString,
    pub(crate) query: SharedString,
    pub(crate) results: Vec<SearchResult>,
    pub(crate) suggestions: Vec<SharedString>,
    pub(crate) on_query: Option<SearchHandler>,
    pub(crate) on_submit: Option<SearchHandler>,
    pub(crate) on_pick: Option<SearchHandler>,
}

pub fn page_search(placeholder: impl Into<SharedString>) -> PageSearch {
    PageSearch {
        placeholder: placeholder.into(),
        query: SharedString::default(),
        results: Vec::new(),
        suggestions: Vec::new(),
        on_query: None,
        on_submit: None,
        on_pick: None,
    }
}

impl PageSearch {
    /// The query as the app last took it from `on_query`.
    pub fn query(mut self, query: impl Into<SharedString>) -> Self {
        self.query = query.into();
        self
    }

    pub fn results(mut self, results: impl IntoIterator<Item = SearchResult>) -> Self {
        self.results = results.into_iter().collect();
        self
    }

    /// Shown while the query is empty, newest first; picking one searches for it.
    pub fn suggestions(mut self, suggestions: impl IntoIterator<Item = SharedString>) -> Self {
        self.suggestions = suggestions.into_iter().collect();
        self
    }

    /// Called a turn after each edit, with the whole query.
    pub fn on_query(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_query = Some(Rc::new(handler));
        self
    }

    /// Called when the keyboard's search key is pressed, with the query.
    pub fn on_submit(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Called with a result's id when one is picked; the search view closes.
    pub fn on_pick(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}
