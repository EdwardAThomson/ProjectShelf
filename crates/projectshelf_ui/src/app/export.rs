//! Markdown/CSV export of project reports.

use super::*;

impl ProjectShelfApp {
    pub(crate) fn build_export_row(&self, p: &Project) -> ExportRow {
        let tags = self
            .db
            .as_ref()
            .and_then(|db| db.get_tags(&p.project_id).ok())
            .unwrap_or_default();
        ExportRow {
            name: p.name.clone(),
            path: p.path.clone(),
            language: p.primary_language.clone().unwrap_or_default(),
            branch: p.branch.clone().unwrap_or_default(),
            dirty: p.dirty,
            last_commit: p.last_commit_ts.map(format_timestamp).unwrap_or_default(),
            tags: tags.join(" "),
            health: p.health,
        }
    }

    /// Write `rows` to `<stem>.{md,csv}` in the app data dir, recording the
    /// outcome in `export_status`. `label` is used in the success message.
    pub(crate) fn write_export(&mut self, rows: &[ExportRow], format: ExportFormat, stem: &str, label: &str) {
        let content = match format {
            ExportFormat::Markdown => render_markdown(rows),
            ExportFormat::Csv => render_csv(rows),
        };
        let ext = match format {
            ExportFormat::Markdown => "md",
            ExportFormat::Csv => "csv",
        };
        let dir = config::data_dir();
        let out_path = dir.join(format!("{stem}.{ext}"));

        self.export_status = match std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&out_path, content))
        {
            Ok(()) => format!("Exported {label} → {}", out_path.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    pub(crate) fn export_report(&mut self, format: ExportFormat) {
        let rows: Vec<ExportRow> = self
            .projects
            .iter()
            .map(|p| self.build_export_row(p))
            .collect();
        let label = format!("{} projects", rows.len());
        self.write_export(&rows, format, "projectshelf-report", &label);
    }

    pub(crate) fn export_single(&mut self, format: ExportFormat, project: &Project) {
        let row = self.build_export_row(project);
        let stem = format!("project-{}", sanitize_filename(&project.name));
        let label = project.name.clone();
        self.write_export(&[row], format, &stem, &label);
    }

}

#[derive(Clone, Copy)]
pub(crate) enum ExportFormat {
    Markdown,
    Csv,
}

pub(crate) struct ExportRow {
    name: String,
    path: String,
    language: String,
    branch: String,
    dirty: bool,
    last_commit: String,
    tags: String,
    health: projectshelf_core::HealthChecks,
}

pub(crate) const EXPORT_HEADERS: [&str; 11] = [
    "Name", "Path", "Language", "Branch", "Dirty", "Last Commit", "Tags", "README", "License",
    "Tests", "CI",
];

pub(crate) fn export_cells(r: &ExportRow) -> [String; 11] {
    let yn = |b: bool| if b { "yes" } else { "no" }.to_string();
    [
        r.name.clone(),
        r.path.clone(),
        r.language.clone(),
        r.branch.clone(),
        yn(r.dirty),
        r.last_commit.clone(),
        r.tags.clone(),
        yn(r.health.has_readme),
        yn(r.health.has_license),
        yn(r.health.has_tests),
        yn(r.health.has_ci),
    ]
}

pub(crate) fn render_markdown(rows: &[ExportRow]) -> String {
    let mut out = String::from("# ProjectShelf Report\n\n");
    out.push_str(&format!("| {} |\n", EXPORT_HEADERS.join(" | ")));
    out.push_str(&format!("|{}\n", " --- |".repeat(EXPORT_HEADERS.len())));
    for r in rows {
        let cells: Vec<String> = export_cells(r)
            .iter()
            .map(|c| c.replace('|', "\\|"))
            .collect();
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    out
}

pub(crate) fn render_csv(rows: &[ExportRow]) -> String {
    let mut out = String::new();
    out.push_str(&EXPORT_HEADERS.join(","));
    out.push('\n');
    for r in rows {
        let cells: Vec<String> = export_cells(r).iter().map(|c| csv_escape(c)).collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

pub(crate) fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Reduce a project name to a safe filename stem (alphanumerics, `-`, `_`).
pub(crate) fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "unnamed".to_string()
    } else {
        trimmed.to_string()
    }
}
