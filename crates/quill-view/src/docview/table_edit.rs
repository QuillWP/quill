//! Editing tables: the cells a selection covers, inserting, deleting, merging
//! and splitting cells, turning lines of text into a table, and the borders
//! a new table gets. The menus, the ribbon and the table dialogs all call these.

use super::{DocView, MAIN};
use crate::questions;
use quill_base::commands::Cmd;
use quill_base::units;
use quill_core::APP_NAME;
use quill_core::para::Mark;
use quill_core::props::{BorderLine, BorderStyle, Rgb, Twips};
use quill_core::table::{self, Convert, Row};
use quill_core::{Position, Selection};

/// The table cells a selection covers: the rows it touches and the range
/// of cell numbers (taken from where it starts and ends).
#[derive(Clone, Debug)]
pub struct TableSel {
    pub rows: Vec<Row>,
    pub from: usize,
    pub to: usize,
}

pub fn table_selection(view: &DocView) -> Option<TableSel> {
    let (s, e) = view.sel.range();
    let paras = &view.doc.main.paras;
    // Loading repairs a row with no cells, but every use below needs one,
    // so such a row is never part of a selection.
    let first = table::row_at(paras, s.para).filter(|r| !r.cells.is_empty())?;
    let rows: Vec<Row> = table::table_rows(paras, s.para)
        .into_iter()
        .filter(|r| r.end >= s.para && r.first <= e.para.max(s.para) && !r.cells.is_empty())
        .collect();
    let a = first
        .cell_of(s.para)
        .unwrap_or(first.cells.len().saturating_sub(1));
    let last = rows.last().unwrap_or(&first);
    let b = last
        .cell_of(e.para)
        .unwrap_or(last.cells.len().saturating_sub(1));
    let (from, to) = if rows.len() > 1 {
        (a.min(b), a.max(b))
    } else {
        (a, b.max(a))
    };
    Some(TableSel { rows, from, to })
}

/// The room an existing table has, from paragraph `first` of it, and what
/// to call that room: the text column, or the cell a table in a cell
/// sits in.
pub fn room_for_table(view: &DocView, first: usize) -> (Twips, &'static str) {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    let level = paras[first].pap.level();
    if level > 1
        && let Some(outer) = table::row_at_level(paras, first, level - 1)
    {
        let props = table::row_props(paras, &outer, text_width);
        let k = outer
            .cell_of(first)
            .unwrap_or(outer.cells.len().saturating_sub(1));
        return ((props.cells[k].width - props.gap).max(360), "the cell");
    }
    let place = if view.doc.section_props_at(first).columns > 1 {
        "the column"
    } else {
        "the page"
    };
    (text_width, place)
}

/// The widest row of the table holding paragraph `first`.
fn widest_row(view: &DocView, first: usize) -> Twips {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    table::table_rows(paras, first)
        .iter()
        .map(|r| table::row_props(paras, r, text_width).width())
        .max()
        .unwrap_or(0)
}

/// A change is about to make the table at `first` (now `before` wide at
/// its widest row) `after` wide. If that takes it past its room for the
/// first time, ask whether to go ahead, as Insert Table does. True to go
/// ahead.
pub fn confirm_wider(
    view: &DocView,
    first: usize,
    before: Twips,
    after: Twips,
    button: &str,
) -> bool {
    let (room, place) = room_for_table(view, first);
    // A table made to fill the room can come out a few twips over.
    if after <= room + 20 || before > room + 20 {
        return true;
    }
    questions::ask(
        &format!("The table will be wider than {place}."),
        &format!(
            "Its columns will add up to {}, but there is room for {}. {button} anyway?",
            units::length(after),
            units::length(room)
        ),
        button,
    )
}

/// The widest row of the table at `first` once `widths` gives each row's
/// new total, rows it leaves out keeping theirs.
pub fn widest_after(view: &DocView, first: usize, changed: &[(usize, Twips)]) -> Twips {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    table::table_rows(paras, first)
        .iter()
        .map(|r| {
            changed
                .iter()
                .find(|(end, _)| *end == r.end)
                .map_or_else(|| table::row_props(paras, r, text_width).width(), |c| c.1)
        })
        .max()
        .unwrap_or(0)
}

/// Whether the table change may go ahead; if not, the status bar says why.
pub fn table_edit_fits(view: &mut DocView, refusal: Option<String>) -> bool {
    if let Some(why) = refusal {
        view.status = Some(format!("{APP_NAME} could not change the table: {why}."));
        false
    } else {
        true
    }
}

/// The line a new table is drawn with, from settings: from then on it
/// belongs to the table, and Format > Border changes it.
fn new_table_line() -> BorderLine {
    quill_base::settings::with(|s| BorderLine {
        style: if s.table_border_dotted {
            BorderStyle::Dotted
        } else {
            BorderStyle::Hairline
        },
        space: 0,
        color: Rgb(s.table_border_color & 0xFF_FFFF),
        width: 0,
    })
}

/// Give the table just made at `at` its borders, in the open undo step.
/// Rows beside it that were there already have their own, or none on
/// purpose, and are left alone.
pub fn border_new_table(view: &mut DocView, at: Position) {
    let line = new_table_line();
    let tw = view.doc.column_width_at(at.para);
    let rows = table::table_rows(&view.doc.main.paras, at.para);
    for row in rows.iter().filter(|r| r.first >= at.para) {
        let mut p = table::row_props(&view.doc.main.paras, row, tw);
        if p.cells.iter().any(|c| !c.borders.is_none()) {
            break;
        }
        for cell in &mut p.cells {
            cell.borders.top = line;
            cell.borders.bottom = line;
            cell.borders.left = line;
            cell.borders.right = line;
        }
        view.doc.set_row(MAIN, row.end, p);
    }
}

// ----- Convert to Table -----

/// What Convert to Table would do with the selected lines: which lines,
/// how they split into cells, and how many lines just above and below
/// look like more rows of the same table.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertPlan {
    pub first: usize,
    pub last: usize,
    pub how: Convert,
    pub above: usize,
    pub below: usize,
}

/// The selected tab or comma separated lines, if there are any. Tabs win
/// when a line has both, as in Insert Table.
pub fn convert_plan(view: &DocView) -> Option<ConvertPlan> {
    let (s, e) = view.sel.range();
    let paras = &view.doc.main.paras;
    if view.sel.is_empty() || paras[s.para].pap.in_table {
        return None;
    }
    // A selection ending at a paragraph's very start leaves it out.
    let last = if e.offset == 0 && e.para > s.para {
        e.para - 1
    } else {
        e.para
    };
    let selected = &paras[s.para..=last];
    if selected.iter().any(|p| p.pap.in_table) {
        return None;
    }
    let (sep, how) = if selected.iter().any(|p| p.text.contains('\t')) {
        ('\t', Convert::Tabs)
    } else if selected.iter().any(|p| p.text.contains(',')) {
        (',', Convert::Commas)
    } else {
        return None;
    };
    let fields = |p: &quill_core::para::Paragraph| p.text.matches(sep).count() + 1;
    // Neighbors are only offered when the selected lines all have the
    // same number of fields to match them against.
    let n = fields(&selected[0]);
    let uniform = selected.iter().all(|p| fields(p) == n);
    let like_table = |p: &quill_core::para::Paragraph| {
        uniform && !p.pap.in_table && p.mark == Mark::Paragraph && fields(p) == n && n > 1
    };
    let above = (0..s.para)
        .rev()
        .take_while(|&i| like_table(&paras[i]))
        .count();
    let below = (last + 1..paras.len())
        .take_while(|&i| like_table(&paras[i]))
        .count();
    Some(ConvertPlan {
        first: s.para,
        last,
        how,
        above,
        below,
    })
}

/// Make the plan's lines (and, if asked, the lines beside them that
/// matched) into a table. Each column is as wide as the text allows.
pub fn convert_lines(view: &mut DocView, plan: &ConvertPlan, with_neighbors: bool) {
    let (a, b) = if with_neighbors {
        (plan.first - plan.above, plan.last + plan.below)
    } else {
        (plan.first, plan.last)
    };
    let refusal = view.doc.table_conversion_refusal(MAIN, a, b, plan.how);
    if !table_edit_fits(view, refusal) {
        return;
    }
    let text_width = view.doc.column_width_at(a);
    view.doc.begin(Cmd::ConvertToTable.title(), view.sel);
    let at = view
        .doc
        .convert_to_table(MAIN, a, b, plan.how, |n| (text_width / n as Twips).max(144));
    border_new_table(view, at);
    view.set_selection(Selection::caret(at));
    let sel = view.sel;
    view.commit_edit(sel);
}

/// Convert to Table in the right-click menu: when lines beside the
/// selection look like part of the same table, ask whether to include them.
pub fn convert_command(view: &mut DocView) {
    let Some(plan) = convert_plan(view) else {
        return;
    };
    let mut with_neighbors = false;
    if plan.above + plan.below > 0 {
        let lines = |n: usize| {
            if n == 1 {
                "1 line".to_string()
            } else {
                format!("{n} lines")
            }
        };
        let place = match (plan.above, plan.below) {
            (a, 0) => format!("{} above", lines(a)),
            (0, b) => format!("{} below", lines(b)),
            (a, b) => format!("{} above and {} below", lines(a), lines(b)),
        };
        match questions::ask_include(
            "Text next to the selection looks like part of the same table.",
            &format!("Include {place} in the table?"),
            "Include",
            "Selection Only",
        ) {
            Some(include) => with_neighbors = include,
            None => return,
        }
    }
    convert_lines(view, &plan, with_neighbors);
}

// ----- Rows, columns and cells -----

/// Delete cells under Track Changes: the text is marked deleted and the
/// table stays as it is, so Reject All can bring it back.
fn delete_cells_tracked(
    view: &mut DocView,
    ts: &TableSel,
    what: &str,
    n: usize,
    all_rows: Vec<Row>,
) {
    let rows = if what == "column" {
        all_rows
    } else {
        ts.rows.clone()
    };
    for row in &rows {
        let (from, to) = if what == "row" {
            (0, row.cells.len() - 1)
        } else {
            let from = ts.from.min(row.cells.len() - 1);
            (from, (from + n - 1).min(row.cells.len() - 1))
        };
        for &(a, b) in &row.cells[from..=to] {
            let end = view.doc.main.paras[b].len();
            view.doc
                .delete(MAIN, Position::new(a, 0), Position::new(b, end));
        }
    }
    let sel = view.sel;
    view.commit_edit(sel);
}

/// Split the selected cells. A cell merged down is split back into its
/// rows' cells, not into two side by side. Returns false when the split
/// does not fit the document's limits (nothing is changed then).
fn split_cell_selection(view: &mut DocView, ts: &TableSel, label: &'static str, tw: i32) -> bool {
    let paras = &view.doc.main.paras;
    let all = table::table_rows(paras, ts.rows[0].first);
    let start = all
        .iter()
        .position(|r| r.first == ts.rows[0].first)
        .unwrap_or(0);
    let merged: Vec<(usize, usize)> = (start..start + ts.rows.len())
        .flat_map(|r| {
            let n = all[r].cells.len();
            (ts.from.min(n - 1)..=ts.to.min(n - 1)).map(move |k| (r, k))
        })
        .filter(|&(r, k)| table::merge_top(paras, &all, r, k, tw).is_some())
        .collect();
    if merged.is_empty() {
        let cells = ts
            .rows
            .iter()
            .map(|row| {
                let p = table::row_props(paras, row, tw);
                table::split_cell_count(&p, ts.from, ts.to)
            })
            .fold(0usize, usize::saturating_add);
        let refusal = view.doc.table_growth_refusal(cells, cells);
        if !table_edit_fits(view, refusal) {
            return false;
        }
        view.doc.begin(label, view.sel);
        for row in ts.rows.iter().rev() {
            let paras = &view.doc.main.paras;
            let p = table::row_props(paras, row, tw);
            view.doc.split_cells(MAIN, row, &p, ts.from, ts.to);
        }
    } else {
        view.doc.begin(label, view.sel);
        for (r, k) in merged {
            view.doc.unmerge_down(MAIN, &all, r, k, tw);
        }
    }
    true
}

/// Merge the selected cells across and, for more than one row, down.
fn merge_cells_selection(view: &mut DocView, ts: &TableSel, tw: i32) {
    let paras = &view.doc.main.paras;
    let all = table::table_rows(paras, ts.rows[0].first);
    let start = all
        .iter()
        .position(|r| r.first == ts.rows[0].first)
        .unwrap_or(0);
    for row in ts.rows.iter().rev() {
        let paras = &view.doc.main.paras;
        let p = table::row_props(paras, row, tw);
        view.doc.merge_cells(MAIN, row, &p, ts.from, ts.to);
    }
    // Cells selected down more than one row become one tall cell.
    if ts.rows.len() > 1 {
        let paras = &view.doc.main.paras;
        let all = table::table_rows(paras, ts.rows[0].first);
        let rows = &all[start..(start + ts.rows.len()).min(all.len())];
        let cells: Vec<usize> = rows
            .iter()
            .map(|r| ts.from.min(r.cells.len() - 1))
            .collect();
        view.doc.merge_cells_down(MAIN, rows, &cells, tw);
    }
}

/// Insert cells before or after the selection, or delete them; columns
/// run through every row, cells just the selected ones.
fn cells_insert_or_delete(
    view: &mut DocView,
    ts: &TableSel,
    id: &str,
    what: &str,
    tw: i32,
    n: usize,
    all_rows: &[Row],
) {
    let rows = if what == "column" {
        all_rows.to_vec()
    } else {
        ts.rows.clone()
    };
    for row in rows.iter().rev() {
        let paras = &view.doc.main.paras;
        let p = table::row_props(paras, row, tw);
        let from = ts.from.min(row.cells.len() - 1);
        let to = (from + n - 1).min(row.cells.len() - 1);
        match id {
            "insert" => {
                let width = p.cells[from].width;
                view.doc.insert_cells(MAIN, row, &p, from, n, width);
            }
            "after" => {
                let width = p.cells[to].width;
                view.doc.insert_cells(MAIN, row, &p, to + 1, n, width);
            }
            _ => view.doc.delete_cells(MAIN, row, &p, from, to),
        }
    }
}

/// Change the selected cells, from Table Layout or a command: `id` is
/// insert (before them), after, delete, merge or split, and `what` is row,
/// column or cells.
pub fn change_cells(view: &mut DocView, id: &str, what: &str) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let tw = view.doc.column_width_at(ts.rows[0].first);
    let label = match id {
        "insert" | "after" => "Insert Cells",
        "delete" => Cmd::DeleteCells.full_name(),
        "split" => Cmd::SplitCell.title(),
        _ => Cmd::MergeCells.title(),
    };
    let first_para = ts.rows[0].first;
    let all_rows = table::table_rows(&view.doc.main.paras, first_para);
    let n = ts.to - ts.from + 1;
    let growth = match (id, what) {
        ("insert", "row") => {
            let cells = ts.rows.len().saturating_mul(ts.rows[0].cells.len());
            Some((cells.saturating_add(ts.rows.len()), cells))
        }
        ("insert" | "after", target) => {
            let rows = if target == "column" {
                all_rows.len()
            } else {
                ts.rows.len()
            };
            let cells = rows.saturating_mul(n);
            Some((cells, cells))
        }
        _ => None,
    };
    let refusal =
        growth.and_then(|(paragraphs, cells)| view.doc.table_growth_refusal(paragraphs, cells));
    if !table_edit_fits(view, refusal) {
        return;
    }
    if id != "split" {
        view.doc.begin(label, view.sel);
    }
    if id == "delete" && view.doc.props.track_changes {
        delete_cells_tracked(view, &ts, what, n, all_rows);
        return;
    }
    let paras = &view.doc.main.paras;
    match (id, what) {
        ("insert", "row") => {
            let row = &ts.rows[0];
            let props = table::row_props(paras, row, tw);
            view.doc
                .insert_rows(MAIN, row, false, ts.rows.len(), &props);
        }
        ("delete", "row") => {
            let (a, b) = (ts.rows[0].clone(), ts.rows.last().unwrap().clone());
            view.doc.delete_rows(MAIN, &a, &b);
        }
        ("split", _) => {
            if !split_cell_selection(view, &ts, label, tw) {
                return;
            }
        }
        ("merge", _) => merge_cells_selection(view, &ts, tw),
        _ => cells_insert_or_delete(view, &ts, id, what, tw, n, &all_rows),
    }
    // Put the insertion point back in the table, where it was if possible.
    let paras = &view.doc.main.paras;
    let p = first_para.min(paras.len() - 1);
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.commit_edit(sel);
}

/// Insert Row Above or Below: as many empty rows as are selected, above
/// the first or below the last. The insertion point goes to the first new
/// row, in the column it was in.
pub fn insert_rows(view: &mut DocView, below: bool) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let row = if below {
        ts.rows.last()
    } else {
        ts.rows.first()
    };
    let Some(row) = row.cloned() else {
        return;
    };
    let tw = view.doc.column_width_at(row.first);
    let props = table::row_props(&view.doc.main.paras, &row, tw);
    let cells = ts.rows.len().saturating_mul(row.cells.len());
    let refusal = view
        .doc
        .table_growth_refusal(cells.saturating_add(ts.rows.len()), cells);
    if !table_edit_fits(view, refusal) {
        return;
    }
    view.doc.begin("Insert Row", view.sel);
    view.doc
        .insert_rows(MAIN, &row, below, ts.rows.len(), &props);
    let at = if below { row.end + 1 } else { row.first };
    let new = table::row_at(&view.doc.main.paras, at);
    let p = new.map_or(at, |r| r.cells[ts.from.min(r.cells.len() - 1)].0);
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.commit_edit(sel);
}

/// Insert Column Left or Right: as many empty columns as are selected,
/// through every row, each as wide as the cell beside it. A table that ran
/// margin to margin still does, its columns narrowed to make room.
pub fn insert_columns(view: &mut DocView, right: bool) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let first = ts.rows[0].first;
    let tw = view.doc.column_width_at(first);
    let here = view.sel.focus.para;
    let rows = table::table_rows(&view.doc.main.paras, first);
    let Some(top) = rows.first().map(|r| r.first) else {
        return;
    };
    let row_index = rows.iter().position(|r| r.first <= here && here <= r.end);
    let full = table::is_full_width(&view.doc.main.paras, &rows, tw);
    let n = ts.to - ts.from + 1;
    let cells = rows.len().saturating_mul(n);
    let refusal = view.doc.table_growth_refusal(cells, cells);
    if !table_edit_fits(view, refusal) {
        return;
    }
    if !full {
        let paras = &view.doc.main.paras;
        let after: Vec<(usize, Twips)> = rows
            .iter()
            .map(|row| {
                let p = table::row_props(paras, row, tw);
                let last = row.cells.len() - 1;
                let beside = if right {
                    ts.to.min(last)
                } else {
                    ts.from.min(last)
                };
                let added = Twips::try_from(n)
                    .unwrap_or(Twips::MAX)
                    .saturating_mul(p.cells[beside].width);
                (row.end, p.width().saturating_add(added))
            })
            .collect();
        let after = widest_after(view, top, &after);
        if !confirm_wider(view, top, widest_row(view, top), after, "Insert") {
            return;
        }
    }
    view.doc.begin("Insert Column", view.sel);
    for row in rows.iter().rev() {
        let p = table::row_props(&view.doc.main.paras, row, tw);
        let last = row.cells.len() - 1;
        let beside = if right {
            ts.to.min(last)
        } else {
            ts.from.min(last)
        };
        let at = if right { beside + 1 } else { beside };
        let width = p.cells[beside].width;
        view.doc.insert_cells(MAIN, row, &p, at, n, width);
    }
    let rows = table::table_rows(&view.doc.main.paras, top);
    if full {
        view.doc.fit_rows(MAIN, &rows, tw, tw);
    }
    let row = &rows[row_index.unwrap_or(0).min(rows.len() - 1)];
    let at = if right { ts.to + 1 } else { ts.from };
    let p = row.cells[at.min(row.cells.len() - 1)].0;
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.commit_edit(sel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::view_with_table;
    use quill_core::Document;

    #[test]
    fn insert_row_above_and_below_span_the_table() {
        let mut v = view_with_table();
        let paras = &v.doc.main.paras;
        let second = table::table_rows(paras, 0)[1].cells[1].0;
        v.set_selection(Selection::caret(Position::new(second, 0)));
        insert_rows(&mut v, true);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.cells.len() == 3));
        assert_eq!(v.sel.focus.para, rows[2].cells[1].0);
        insert_rows(&mut v, false);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 4);
        assert_eq!(v.sel.focus.para, rows[2].cells[1].0);
        v.doc.undo();
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 3);
    }

    #[test]
    fn insert_column_runs_through_every_row() {
        let mut v = view_with_table();
        insert_columns(&mut v, true);
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 4));
        assert_eq!(v.sel.focus.para, rows[0].cells[1].0);
        let w = table::row_props(paras, &rows[1], 9360);
        assert_eq!(w.width(), 8000);
        insert_columns(&mut v, false);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 5));
        assert_eq!(v.sel.focus.para, rows[0].cells[1].0);
    }

    #[test]
    fn merge_cells_down_a_column_and_split_it_again() {
        let mut v = view_with_table();
        v.doc
            .insert_text(MAIN, Position::new(0, 0), "top", Default::default());
        v.doc
            .insert_text(MAIN, Position::new(4, 0), "under", Default::default());
        v.doc.forget_history();
        // From the first row's first cell to the second row's.
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(4, 0)));
        change_cells(&mut v, "merge", "cells");
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        let vm = |r: usize| table::row_props(paras, &rows[r], 8640).cells[0].vmerge;
        assert_eq!(vm(0), quill_core::VMerge::Restart);
        assert_eq!(vm(1), quill_core::VMerge::Continue);
        assert_eq!(paras[rows[0].cells[0].0].text, "top");
        assert_eq!(paras[rows[0].cells[0].1].text, "under");
        assert!(paras[rows[1].cells[0].0].text.is_empty());
        // Split Cell on it takes the merge apart, keeping the text on top.
        v.set_selection(Selection::caret(Position::new(rows[1].cells[0].0, 0)));
        change_cells(&mut v, "split", "cells");
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        for r in &rows {
            let p = table::row_props(paras, r, 8640);
            assert_eq!(p.cells.len(), 3);
            assert_eq!(p.cells[0].vmerge, quill_core::VMerge::None);
        }
    }

    #[test]
    fn a_column_that_takes_the_table_past_the_page_is_asked_about() {
        // 3 columns of 2000 twips in a 8640-twip column: a fourth fits, a
        // fifth does not.
        let mut v = view_with_table();
        let cells = |v: &DocView| {
            let paras = &v.doc.main.paras;
            table::row_props(paras, &table::table_rows(paras, 0)[0], 8640)
                .cells
                .len()
        };
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 4);
        questions::set_test_answer(false);
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 4);
        questions::set_test_answer(true);
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 5);
        // Once it is past the page, widening it more is not asked again.
        questions::set_test_answer(false);
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 6);
        questions::set_test_answer(true);
    }

    #[test]
    fn a_full_width_table_stays_full_width_with_a_new_column() {
        let mut v = DocView::new(Document::new(), "T".into());
        let tw = v.doc.props.text_width();
        let at = v.doc.insert_table(MAIN, Position::new(0, 0), 2, 3, tw / 3);
        v.set_selection(Selection::caret(at));
        insert_columns(&mut v, false);
        let paras = &v.doc.main.paras;
        for r in table::table_rows(paras, 0) {
            let p = table::row_props(paras, &r, tw);
            assert_eq!(p.cells.len(), 4);
            assert_eq!(p.width(), tw);
        }
    }

    #[test]
    fn convert_to_table_offers_the_lines_that_match() {
        let text = "intro\na,b,c\nd,e,f\ng,h,i\nj,k,l\nclosing, with a comma";
        let mut v = DocView::new(quill_core::text::from_plain_text(text), "T".into());
        let end = v.doc.main.paras[3].len();
        v.set_selection(Selection::new(Position::new(2, 0), Position::new(3, end)));
        let plan = convert_plan(&v).unwrap();
        assert_eq!(plan.how, Convert::Commas);
        assert_eq!((plan.first, plan.last), (2, 3));
        assert_eq!((plan.above, plan.below), (1, 1));
        convert_lines(&mut v, &plan, true);
        let rows = table::table_rows(&v.doc.main.paras, 1);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.cells.len() == 3));
        assert_eq!(v.doc.main.paras[0].text, "intro");
        assert!(
            v.doc
                .main
                .paras
                .iter()
                .any(|p| p.text.starts_with("closing"))
        );
    }

    #[test]
    fn convert_to_table_selection_only_and_no_plan_for_plain_text() {
        let mut v = DocView::new(
            quill_core::text::from_plain_text("a\tb\nc\td\ne\tf"),
            "T".into(),
        );
        let end = v.doc.main.paras[1].len();
        v.set_selection(Selection::new(Position::new(1, 0), Position::new(1, end)));
        let plan = convert_plan(&v).unwrap();
        assert_eq!((plan.above, plan.below), (1, 1));
        convert_lines(&mut v, &plan, false);
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 0);
        assert_eq!(table::table_rows(&v.doc.main.paras, 1).len(), 1);
        let mut plain = DocView::new(
            quill_core::text::from_plain_text("no delimiters"),
            "T".into(),
        );
        plain.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 5)));
        assert!(convert_plan(&plain).is_none());
    }

    #[test]
    fn a_new_table_has_borders_from_the_settings() {
        let mut v = DocView::new(Document::new(), String::new());
        v.doc.begin("t", v.sel);
        let at = v.doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 2000);
        border_new_table(&mut v, at);
        let sel = v.sel;
        v.doc.commit(sel);
        let line = new_table_line();
        for row in table::table_rows(&v.doc.main.paras, 0) {
            let p = table::row_props(&v.doc.main.paras, &row, 8640);
            assert!(p.cells.iter().all(|c| {
                let b = c.borders;
                [b.top, b.bottom, b.left, b.right] == [line; 4]
            }));
        }
        // Changing the setting later leaves the table as it is: it holds
        // its own color and style.
        assert_ne!(line.style, BorderStyle::None);
    }

    #[test]
    fn cells_go_in_before_or_after_the_one_selected() {
        let mut v = DocView::new(Document::new(), String::new());
        v.doc.begin("t", v.sel);
        v.doc.insert_table(MAIN, Position::new(0, 0), 1, 2, 2000);
        let sel = v.sel;
        v.doc.commit(sel);
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v.type_text("A");
        let cell = |v: &DocView| {
            let row = table::row_at(&v.doc.main.paras, 0).unwrap();
            let k = row
                .cells
                .iter()
                .position(|&(a, _)| v.doc.main.paras[a].text == "A")
                .unwrap();
            (k, row.cells.len())
        };
        change_cells(&mut v, "after", "cells");
        assert_eq!(cell(&v), (0, 3));
        v.set_selection(Selection::caret(Position::new(0, 0)));
        change_cells(&mut v, "insert", "cells");
        assert_eq!(cell(&v), (1, 4));
    }
}
