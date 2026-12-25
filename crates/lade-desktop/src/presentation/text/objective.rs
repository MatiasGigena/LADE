//! Text that describes an Objective as a whole: its status line, its row in the rail and the
//! rows of its details section.

use super::format;
use crate::presentation::state::model::{ObjectiveDetail, ObjectiveSummary};

pub fn status_line(summary: &ObjectiveSummary) -> (&'static str, String) {
    let (sign, text) = format::status_pill(summary.lifecycle, summary.attention);
    if summary.badges.is_empty() {
        (sign, text.to_owned())
    } else {
        (sign, format!("{text} · {}", summary.badge_text()))
    }
}

/// Whether the rail row shows the status sign: only for what its group heading does not say.
pub fn row_shows_sign(summary: &ObjectiveSummary) -> bool {
    !summary.badges.is_empty() || summary.lifecycle.is_archived()
}

/// One identifier in the details section: as shown, and in full for its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailRow {
    pub key: &'static str,
    pub value: String,
    pub full: String,
}

pub fn details_rows(detail: &ObjectiveDetail) -> [DetailRow; 2] {
    [
        DetailRow {
            key: "Branch",
            value: detail.branch.clone(),
            full: detail.branch.clone(),
        },
        DetailRow {
            key: "Start commit",
            value: detail.start_commit.short().to_owned(),
            full: detail.start_commit.hex.clone(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::state::model::{Badge, Lifecycle};
    use crate::presentation::test_fixture;

    #[test]
    fn the_list_row_shows_a_sign_only_for_what_its_group_does_not_say() {
        let base = test_fixture::details().into_iter().next().unwrap();
        let mut s = base.summary.clone();
        s.badges = vec![Badge::VerificationFailed, Badge::UnsentDrafts];
        assert!(row_shows_sign(&s));
        assert!(status_line(&s).1.contains(" · check failed"));
        s.badges.clear();
        s.lifecycle = Lifecycle::Active;
        assert!(!row_shows_sign(&s));
        s.lifecycle = Lifecycle::Integrated;
        assert!(row_shows_sign(&s));
    }

    #[test]
    fn details_hold_only_what_no_other_surface_shows() {
        let d = test_fixture::details()
            .into_iter()
            .find(|d| d.session.is_some())
            .unwrap();
        let rows = details_rows(&d);
        assert_eq!(rows.each_ref().map(|r| r.key), ["Branch", "Start commit"]);
        assert_eq!(rows[1].full, d.start_commit.hex);
    }
}
