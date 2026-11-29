/// The components a path shows, each with the path up to it, which a click on it reports.
pub(crate) fn components(path: &str) -> Vec<(String, String)> {
    let separator = if path.contains('\\') { '\\' } else { '/' };
    let mut out = Vec::new();
    let mut offset = 0;
    for part in path.split(separator) {
        let end = offset + part.len();
        if !part.is_empty() {
            out.push((part.to_owned(), path[..end].to_owned()));
        }
        offset = end + separator.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::components;

    fn paths(path: &str) -> Vec<String> {
        components(path).into_iter().map(|(_, full)| full).collect()
    }

    #[test]
    fn each_component_reports_the_path_up_to_it() {
        assert_eq!(
            paths("/Users/luke/Documents"),
            ["/Users", "/Users/luke", "/Users/luke/Documents"]
        );
        assert_eq!(
            paths(r"C:\Projects\app"),
            ["C:", r"C:\Projects", r"C:\Projects\app"]
        );
    }

    #[test]
    fn empty_components_are_skipped_and_titles_kept() {
        assert_eq!(paths("a//b/"), ["a", "a//b"]);
        assert!(components("").is_empty());
        assert_eq!(components("/x")[0].0, "x");
    }
}
