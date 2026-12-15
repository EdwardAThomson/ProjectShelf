//! Grouping and counting board items for display. Shared by the CLI and the
//! desktop UI so both order statuses the same way.

use crate::model::{BoardItem, repo_slug_from_url};
use std::collections::HashMap;

/// The label that marks work waiting on the board's owner.
pub const WAITING_LABEL: &str = "waiting-on-ed";

/// Display order for the usual Status values. Other values follow in board
/// order, then items with no status.
pub const STATUS_ORDER: &[&str] = &[
    "In progress",
    "In review",
    "Ready",
    "Todo",
    "Backlog",
    "Done",
];

pub const NO_STATUS: &str = "No status";

/// Which items to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemFilter {
    /// Only items from this repository (`owner/name`, case-insensitive).
    pub repo: Option<String>,
    /// Only items carrying [`WAITING_LABEL`].
    pub waiting_only: bool,
    /// Include closed/merged items, archived items and the Done column.
    pub include_done: bool,
}

impl ItemFilter {
    pub fn matches(&self, item: &BoardItem) -> bool {
        if let Some(repo) = &self.repo
            && !item
                .repository
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(repo))
        {
            return false;
        }
        if self.waiting_only && !item.has_label(WAITING_LABEL) {
            return false;
        }
        self.include_done || is_active(item)
    }
}

/// Open, not archived, and not in the Done column.
pub fn is_active(item: &BoardItem) -> bool {
    !item.archived
        && item.is_open()
        && !item
            .status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("Done"))
}

fn status_rank(status: Option<&str>) -> usize {
    match status {
        None => usize::MAX,
        Some(s) => STATUS_ORDER
            .iter()
            .position(|o| o.eq_ignore_ascii_case(s))
            .unwrap_or(STATUS_ORDER.len()),
    }
}

/// Filter items and group them by status, in display order. Within a group
/// items keep board order; unknown statuses keep first-seen order.
pub fn group_by_status<'a>(
    items: &'a [BoardItem],
    filter: &ItemFilter,
) -> Vec<(String, Vec<&'a BoardItem>)> {
    let mut groups: Vec<(usize, usize, String, Vec<&BoardItem>)> = Vec::new();
    for item in items.iter().filter(|i| filter.matches(i)) {
        let name = item.status.clone().unwrap_or_else(|| NO_STATUS.to_string());
        match groups.iter_mut().find(|g| g.2 == name) {
            Some(g) => g.3.push(item),
            None => {
                let seen = groups.len();
                groups.push((status_rank(item.status.as_deref()), seen, name, vec![item]));
            }
        }
    }
    groups.sort_by_key(|g| (g.0, g.1));
    groups.into_iter().map(|g| (g.2, g.3)).collect()
}

/// Active-item counts for one repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepoCounts {
    pub open: usize,
    pub waiting: usize,
}

/// Active-item counts per repository, keyed by lowercased `owner/name`.
pub fn counts_by_repo(items: &[BoardItem]) -> HashMap<String, RepoCounts> {
    let mut out: HashMap<String, RepoCounts> = HashMap::new();
    for item in items.iter().filter(|i| is_active(i)) {
        if let Some(repo) = &item.repository {
            let c = out.entry(repo.to_lowercase()).or_default();
            c.open += 1;
            if item.has_label(WAITING_LABEL) {
                c.waiting += 1;
            }
        }
    }
    out
}

/// Look up a project's counts by its GitHub web URL.
pub fn counts_for_url(
    counts: &HashMap<String, RepoCounts>,
    github_url: &str,
) -> Option<RepoCounts> {
    counts
        .get(&repo_slug_from_url(github_url)?.to_lowercase())
        .copied()
}

/// Repositories with active items, sorted case-insensitively.
pub fn active_repos(items: &[BoardItem]) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    for item in items.iter().filter(|i| is_active(i)) {
        if let Some(r) = &item.repository
            && !repos.iter().any(|x| x.eq_ignore_ascii_case(r))
        {
            repos.push(r.clone());
        }
    }
    repos.sort_by_key(|r| r.to_lowercase());
    repos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemKind;
    use std::collections::BTreeMap;

    fn item(id: &str, repo: &str, status: Option<&str>, state: &str, labels: &[&str]) -> BoardItem {
        BoardItem {
            item_id: id.into(),
            kind: ItemKind::Issue,
            number: Some(1),
            title: id.into(),
            state: Some(state.into()),
            is_draft: false,
            url: None,
            repository: Some(repo.into()),
            status: status.map(str::to_string),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            assignees: vec![],
            fields: BTreeMap::new(),
            updated_at: None,
            archived: false,
        }
    }

    fn sample() -> Vec<BoardItem> {
        vec![
            item("a", "E/site", Some("Backlog"), "OPEN", &[]),
            item("b", "E/site", None, "OPEN", &[]),
            item(
                "c",
                "E/Shelf",
                Some("In progress"),
                "OPEN",
                &["waiting-on-ed"],
            ),
            item("d", "E/site", Some("Parked"), "OPEN", &[]),
            item("e", "E/shelf", Some("Done"), "OPEN", &[]),
            item("f", "E/site", Some("In progress"), "CLOSED", &[]),
            item(
                "g",
                "E/site",
                Some("In progress"),
                "OPEN",
                &["Waiting-On-Ed"],
            ),
        ]
    }

    fn ids(groups: &[(String, Vec<&BoardItem>)]) -> Vec<(String, Vec<String>)> {
        groups
            .iter()
            .map(|(s, is)| (s.clone(), is.iter().map(|i| i.item_id.clone()).collect()))
            .collect()
    }

    #[test]
    fn groups_in_status_order_hiding_done() {
        let items = sample();
        let g = ids(&group_by_status(&items, &ItemFilter::default()));
        let expect: Vec<(String, Vec<String>)> = vec![
            ("In progress".into(), vec!["c".into(), "g".into()]),
            ("Backlog".into(), vec!["a".into()]),
            ("Parked".into(), vec!["d".into()]),
            ("No status".into(), vec!["b".into()]),
        ];
        assert_eq!(g, expect);
    }

    #[test]
    fn include_done_shows_closed_and_done() {
        let items = sample();
        let f = ItemFilter {
            include_done: true,
            ..Default::default()
        };
        let g = ids(&group_by_status(&items, &f));
        assert_eq!(
            g[0],
            (
                "In progress".into(),
                vec!["c".into(), "f".into(), "g".into()]
            )
        );
        assert!(
            g.iter()
                .any(|(s, is)| s == "Done" && is == &vec!["e".to_string()])
        );
    }

    #[test]
    fn filters_by_repo_and_waiting() {
        let items = sample();
        let f = ItemFilter {
            repo: Some("e/SHELF".into()),
            ..Default::default()
        };
        assert_eq!(
            ids(&group_by_status(&items, &f)),
            vec![("In progress".into(), vec!["c".into()])]
        );
        let f = ItemFilter {
            waiting_only: true,
            ..Default::default()
        };
        assert_eq!(
            ids(&group_by_status(&items, &f)),
            vec![("In progress".into(), vec!["c".into(), "g".into()])]
        );
    }

    #[test]
    fn counts_per_repo() {
        let items = sample();
        let c = counts_by_repo(&items);
        assert_eq!(
            c["e/site"],
            RepoCounts {
                open: 4,
                waiting: 1
            }
        );
        assert_eq!(
            c["e/shelf"],
            RepoCounts {
                open: 1,
                waiting: 1
            }
        );
        assert_eq!(
            counts_for_url(&c, "https://github.com/E/Site.git"),
            Some(RepoCounts {
                open: 4,
                waiting: 1
            })
        );
        assert_eq!(counts_for_url(&c, "https://github.com/E/other"), None);
        assert_eq!(
            active_repos(&items),
            vec!["E/Shelf".to_string(), "E/site".to_string()]
        );
    }
}
