use super::*;

fn index_fully(h: &mut Huge, settings: &Settings) {
    while !h.complete() {
        INDEX_BUDGET.with(|b| b.set(MAX_INDEX_BYTES_PER_CALL));
        h.advance(settings, u32::MAX, usize::MAX);
    }
}

#[test]
#[ignore]
fn bench_reindex_after_edit() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    let base = "fn a(x: Vec<u8>) {\n    let s = \"(\"; /* { */ f(x[1], |y| { y + 1 });\n}\n".repeat(700_000);
    let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
    index_fully(&mut old, &settings);
    let mut edited = base.clone();
    edited.insert(base.len() * 9 / 10, 'x');
    let t = std::time::Instant::now();
    let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
    index_fully(&mut fresh, &settings);
    let full = t.elapsed();
    let t = std::time::Instant::now();
    let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
    index_fully(&mut reused, &settings);
    println!("re-index after an edit at 90%: fresh {full:?}, reuse {:?}", t.elapsed());
}

#[test]
fn sparse_line_offsets_match_every_line() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    for text in ["a\nbb\n\nccc\né\n".repeat(37), "x\n".repeat(32), "no newline".to_string(), "x\n".repeat(33) + "end"] {
        let h = Huge::new(text.clone(), "a.rs", &settings);
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        assert_eq!(h.lines() as usize, starts.len());
        for (l, &b) in starts.iter().enumerate() {
            assert_eq!(h.byte(l as u32), b, "line {l}");
        }
        assert_eq!(h.byte(h.lines()), text.len());
    }
}

#[test]
fn reuse_matches_fresh_with_deep_unclosed_stacks() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    // Unclosed openers past the depth cap, then ordinary nesting.
    let base = format!("{}{}", "(\n".repeat(3000), "{ [x] }\n(\n".repeat(6000));
    for at in [base.len() / 2, base.len() * 9 / 10] {
        let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
        index_fully(&mut old, &settings);
        for (i, c) in old.checkpoints.iter().enumerate() {
            assert!(c.len() <= MAX_OPEN_DEPTH, "checkpoint {i}");
        }
        let mut edited = base.clone();
        edited.insert_str(at, "(\n");
        let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
        index_fully(&mut fresh, &settings);
        let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
        assert!(reused.indexed > 0);
        index_fully(&mut reused, &settings);
        let pos = |c: Vec<scanner::Open>| c.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>();
        assert!(reused.checkpoints.iter().map(pos).eq(fresh.checkpoints.iter().map(pos)), "edit at {at}");
        assert_eq!(reused.unmatched, fresh.unmatched, "edit at {at}");
    }
}

#[test]
fn reuse_after_edit_matches_a_fresh_index() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    let base = "fn a() {\n  let s = \"}\"; /* ( */ (x[1])\n}\n".repeat(12_000);
    for (at, insert) in [(base.len() / 2, "{ ( "), (10, "\"/*"), (base.len() - 3, ")]}"), (base.len() / 3, "\n\n")] {
        let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
        index_fully(&mut old, &settings);
        let mut edited = base.clone();
        edited.insert_str(at, insert);
        let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
        index_fully(&mut fresh, &settings);
        let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
        if at > base.len() / 2 - 1 {
            assert!(reused.indexed > 0, "edit at {at} should resume past the top");
        }
        index_fully(&mut reused, &settings);
        assert_eq!(reused.checkpoints.len(), fresh.checkpoints.len());
        for (x, y) in reused.checkpoints.iter().zip(fresh.checkpoints.iter()) {
            assert_eq!(x.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>(), y.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>());
        }
        assert_eq!(reused.unmatched, fresh.unmatched, "edit at {at}");
        assert_eq!(reused.line_starts, fresh.line_starts, "edit at {at}");
        assert_eq!(reused.line_count, fresh.line_count, "edit at {at}");
        assert!((0..=fresh.line_count).all(|l| reused.byte(l) == fresh.byte(l)));
        assert!((0..reused.text.len()).all(|i| reused.code.get(i) == fresh.code.get(i)));
    }
}

#[test]
fn byte_chunks_preserve_bracket_positions_and_stacks() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    let text = "{\n  é([]) /* } */\n}\n)\n".repeat(70);
    let full = scanner::scan(&text, &Lang::for_path("a.rs"), settings.skip);
    let run = scanner::scan_brackets_range(&full, settings.kinds, 0, text.len(), 0, &[], false);
    let mut expected: std::collections::HashSet<_> = run.unmatched.into_iter().collect();
    expected.extend(run.stack.iter().map(|o| (o.line, o.col)));
    let mut h = Huge::new(text, "a.rs", &settings);
    assert_eq!(h.line_starts.len(), h.line_starts.capacity());
    while !h.complete() {
        INDEX_BUDGET.with(|b| b.set(7));
        let before = h.indexed;
        h.advance(&settings, u32::MAX, 0);
        assert!((1..=7).contains(&(h.indexed - before)));
    }
    assert_eq!(h.unmatched, expected);
    assert!(h.stack.is_empty());
    reset_index_budget();
}

#[test]
fn long_tokens_and_checkpoint_chunks_obey_call_budget() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    for prefix in ["{/*", "{\"", "{ "] {
        // One enormous checkpoint, including an unterminated comment/string.
        let text = format!("{prefix}{}", "x".repeat(MAX_INDEX_BYTES_PER_CALL * 2 + 31));
        let mut h = Huge::new(text, "a.rs", &settings);
        let mut calls = 0;
        while !h.complete() {
            reset_index_budget();
            let before = h.indexed;
            h.advance(&settings, u32::MAX, 0);
            assert!(h.indexed > before);
            assert!(h.indexed - before <= MAX_INDEX_BYTES_PER_CALL);
            assert_eq!(h.lexed, h.indexed);
            // Repeated advances in the same host call share its budget.
            h.advance(&settings, u32::MAX, 0);
            assert!(h.indexed - before <= MAX_INDEX_BYTES_PER_CALL);
            calls += 1;
        }
        assert_eq!(calls, 3);
        assert_eq!(h.checkpoints.len(), 1);
        assert!(h.unmatched.contains(&(0, 0)));
        assert_eq!(h.stack.len(), 1);
        assert_eq!(h.code.get(h.text.len() - 1), prefix == "{ ");
    }
}

#[test]
fn vertical_tabs_after_newlines_do_not_shift_line_offsets() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let text = "a\n\x0btest\n".repeat(300);
    let h = Huge::new(text.clone(), "a.rs", &Settings::load());
    let starts: Vec<_> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    assert_eq!(h.lines() as usize, starts.len());
    for (line, offset) in starts.into_iter().enumerate() {
        assert_eq!(h.byte(line as u32), offset);
    }
}

#[test]
fn long_identifiers_respect_the_span_budget() {
    let text = "abc".repeat(span::MAX_SPAN_BYTES);
    for center in [0, 1, text.len() / 2, text.len() - 1] {
        let (s, e) = span_around(&text, center, true, true);
        assert!(s <= center && center <= e);
        assert!(e - s <= span::MAX_SPAN_BYTES, "span {s}..{e}");
    }
}

#[test]
fn pending_window_defers_oversized_indent_scan() {
    let _mock = openidea_plugin::mock::MockHost::install();
    let settings = Settings::load();
    assert!(settings.indents);
    let text = format!("{}x", "\t".repeat(LONG_WINDOW_BYTES));
    let mut state = crate::state::FileState::default();
    state.huge = Some(Box::new(Huge::new(text, "a.rs", &settings)));
    state.window = window_around(0);
    INDEX_BUDGET.with(|b| b.set(0));
    crate::RainbowThings::build_window(&settings, &mut state, "a.rs");
    reset_index_budget();
    assert!(state.huge.as_ref().unwrap().pending);
    assert!(state.indents.is_empty());
}
