//! The scrolling strip, end to end: actions and swipes in, window frames out.

mod common;
use belinda::action::Action;
use belinda::geometry::Rect;
use belinda::manager::{Effect, Event};
use common::Mac;

const HALF: f64 = 796.0;
/// Left edge of the viewport, and of the second half-width column.
const LEFT: f64 = 8.0;
const MIDDLE: f64 = 812.0;

#[test]
fn a_lone_window_is_centered_and_two_halves_fill_the_display() {
    let mut mac = Mac::new("");
    mac.open([1]);
    assert_eq!(mac.frames[&1], Rect::new(410.0, 33.0, HALF, 884.0));
    mac.open([2]);
    assert_eq!(mac.frames[&1], Rect::new(LEFT, 33.0, HALF, 884.0));
    assert_eq!(mac.frames[&2], Rect::new(MIDDLE, 33.0, HALF, 884.0));
}

#[test]
fn an_underfull_strip_can_rest_at_the_left() {
    let mut mac = Mac::new("[layout.scrolling]\ncenter_underfull_strip = false");
    mac.open([1]);
    assert_eq!(mac.x(1), LEFT);
}

#[test]
fn opening_more_windows_never_shrinks_the_others() {
    let mut mac = Mac::new("");
    mac.open(1..=6);
    for id in 1..=6 {
        assert_eq!(mac.frames[&id].w, HALF);
    }
    assert_eq!((mac.x(5), mac.x(6)), (LEFT, MIDDLE));
}

#[test]
fn focus_scrolls_the_shortest_distance() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.act("window-focus-left");
    assert_eq!((mac.x(3), mac.x(4)), (LEFT, MIDDLE), "already visible: nothing moves");
    mac.act("window-focus-left");
    assert_eq!((mac.x(2), mac.x(3)), (LEFT, MIDDLE), "revealed at the left edge");
    mac.act("window-focus-right");
    assert_eq!((mac.x(2), mac.x(3)), (LEFT, MIDDLE));
    mac.act("window-focus-right");
    assert_eq!((mac.x(3), mac.x(4)), (LEFT, MIDDLE), "revealed at the right edge");
    mac.act("column-focus-first");
    assert_eq!((mac.focused, mac.x(1)), (Some(1), LEFT));
    mac.act("window-focus-left");
    assert_eq!(mac.focused, Some(1), "the strip ends here");
}

#[test]
fn columns_out_of_view_keep_a_sliver_on_the_display() {
    let mut mac = Mac::new("");
    mac.open(1..=5);
    mac.act("column-focus-first");
    for id in [3, 4, 5] {
        assert_eq!(mac.x(id), 1616.0 - 5.0);
    }
    mac.act("column-focus-last");
    for id in [1, 2, 3] {
        assert_eq!(mac.x(id) + HALF, 5.0);
    }
}

#[test]
fn a_window_opening_without_focus_does_not_scroll() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.open_as(3, "app", "", Rect::new(0.0, 100.0, 500.0, 500.0), false);
    mac.settle();
    assert_eq!((mac.x(1), mac.x(2), mac.x(3)), (LEFT, MIDDLE, 1611.0));
}

#[test]
fn a_new_window_appears_in_place_while_the_others_glide() {
    let mut mac = Mac::new("");
    mac.open([1]);
    let from = mac.x(1);
    mac.open_as(2, "app", "window", Rect::new(300.0, 200.0, 700.0, 500.0), false);
    mac.user_focus(2);
    let placed = mac.x(2);
    mac.run(0.05);
    assert!(mac.x(1) < from && mac.x(1) > LEFT, "the first window is on its way");
    assert_eq!(mac.x(2), placed);
    mac.settle();
    assert_eq!((mac.x(1), mac.x(2)), (LEFT, placed));
}

#[test]
fn a_new_window_beyond_the_edge_does_not_jump_there_and_back() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.open_as(3, "app", "window", Rect::new(300.0, 200.0, 700.0, 500.0), false);
    mac.run(0.02);
    assert!(mac.x(3) < MIDDLE, "still near where it opened");
    mac.user_focus(3);
    assert_eq!(mac.x(3), MIDDLE);
    // Later moves are animated again.
    mac.settle();
    mac.send(Event::Action(Action::parse("window-focus 1").unwrap()));
    mac.run(0.05);
    assert!(mac.x(3) > MIDDLE && mac.x(3) < 1600.0, "gliding out: {}", mac.x(3));
}

#[test]
fn new_columns_open_after_the_focused_one() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("column-focus-first");
    mac.open([4]);
    assert_eq!((mac.x(1), mac.x(4)), (LEFT, MIDDLE));
    mac.act("window-focus-right");
    assert_eq!(mac.focused, Some(2));
}

#[test]
fn the_strip_moves_as_one_rigid_piece() {
    let mut mac = Mac::new("[layout]\noffscreen_sliver = 1");
    mac.open(1..=4);
    mac.send(Event::Action(belinda::action::Action::parse("column-focus-first").unwrap()));
    let mut last = mac.x(3);
    for _ in 0..60 {
        mac.run(1.0 / 120.0);
        // Neighbors keep their distance on every frame in which both are on screen.
        if mac.on_screen(2) && mac.showing(3) > 5000.0 {
            assert!((mac.x(3) - mac.x(2) - HALF - 8.0).abs() <= 1.0);
        }
        assert!(mac.x(3) >= last - 0.5, "no jitter backwards");
        last = mac.x(3);
    }
}

#[test]
fn scrolling_never_resizes() {
    let mut mac = Mac::new("");
    mac.open(1..=5);
    mac.log.clear();
    for action in ["column-focus-first", "column-focus-last", "layout-scroll-left", "column-center"] {
        mac.act(action);
    }
    assert!(!mac.log.is_empty());
    assert!(!mac.log.iter().any(|e| matches!(e, Effect::Place { resize: true, .. })));
}

#[test]
fn reversing_mid_flight_is_smooth() {
    let mut mac = Mac::new("");
    mac.open(1..=3);
    mac.send(Event::Action(belinda::action::Action::ColumnFocusEnd(belinda::strip::Dir::Prev)));
    mac.run(0.05);
    let (mut last, mut largest) = (mac.x(2), 0.0f64);
    mac.send(Event::Action(belinda::action::Action::ColumnFocusEnd(belinda::strip::Dir::Next)));
    for _ in 0..100 {
        mac.run(1.0 / 120.0);
        largest = largest.max((mac.x(2) - last).abs());
        last = mac.x(2);
    }
    assert!(largest < 110.0, "jumped {largest} points in one frame");
    assert_eq!((mac.x(2), mac.x(3)), (LEFT, MIDDLE));
}

// ---- Widths -----------------------------------------------------------------------------------------------------------

#[test]
fn widths_cycle_through_the_presets() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-cycle-primary-extent");
    assert_eq!(mac.frames[&3].w, (0.667f64 * 1608.0).round() - 8.0);
    assert_eq!(mac.frames[&3].right(), 1608.0, "the focused column stays in view");
    mac.act("window-cycle-primary-extent");
    assert_eq!(mac.frames[&3].w, (0.333f64 * 1608.0).round() - 8.0);
    mac.act("window-cycle-primary-extent-back");
    assert!((mac.frames[&3].w - (0.667 * 1608.0 - 8.0)).abs() <= 1.0);
}

#[test]
fn maximize_keeps_gaps_and_restores_the_width() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-toggle-maximize");
    assert_eq!(mac.frames[&3], Rect::new(8.0, 33.0, 1600.0, 884.0));
    mac.act("window-toggle-maximize");
    assert_eq!(mac.frames[&3].w, HALF);
}

#[test]
fn maximize_to_edges_covers_the_usable_area_and_returns_the_strip_to_its_place() {
    for ids in [vec![1], vec![1, 2, 3, 4]] {
        for struts in ["", "[layout.struts]\nleft = 60\nbottom = 10"] {
            let mut mac = Mac::new(struts);
            mac.open(ids.clone());
            for focus in &ids {
                mac.act(&format!("window-focus {focus}"));
                let before = mac.frames.clone();
                mac.act("window-toggle-maximize-to-edges");
                assert_eq!(mac.frames[focus], Rect::new(0.0, 25.0, 1616.0, 900.0), "window {focus} of {ids:?}");
                mac.act("window-toggle-maximize-to-edges");
                assert_eq!(mac.frames, before, "window {focus} of {ids:?}");
            }
        }
    }
}

#[test]
fn wide_columns_pan() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-focus 2");
    mac.act("window-set-primary-extent 2.0");
    assert_eq!(mac.frames[&2].w, 2.0 * 1608.0 - 8.0);
    mac.act("window-focus 1");
    mac.act("window-focus 2");
    assert_eq!(mac.x(2), LEFT, "entered from the left: its left edge shows");
    mac.act("layout-scroll-right");
    assert_eq!(mac.x(2), LEFT - 60.0);
    mac.act("window-focus 3");
    mac.act("window-focus 2");
    assert_eq!(mac.frames[&2].right(), 1608.0, "entered from the right: its right edge shows");
}

#[test]
fn application_minimums_push_neighbors_aside() {
    let mut mac = Mac::new("");
    mac.minimums.insert(2, (1000.0, 0.0));
    mac.open([1, 2]);
    assert_eq!(mac.frames[&2].w, 1000.0);
    assert_eq!(mac.frames[&2].right(), 1608.0);
    assert_eq!(mac.frames[&1].right() + 8.0, mac.x(2), "no overlap");
    // Widening starts from what is on screen.
    mac.act("window-modify-primary-extent +0.1");
    assert!((mac.frames[&2].w - 1160.0).abs() < 3.0, "{}", mac.frames[&2].w);
}

// ---- Centering ----------------------------------------------------------------------------------------------------------

#[test]
fn center_focused_always() {
    let mut mac = Mac::new("[layout.scrolling]\ncenter_focused = \"always\"");
    mac.open([1, 2, 3]);
    for id in [3, 2, 1] {
        mac.act(&format!("window-focus {id}"));
        assert_eq!(mac.x(id), 410.0);
    }
}

#[test]
fn center_on_overflow_only_when_the_pair_does_not_fit() {
    let mut mac = Mac::new("[layout.scrolling]\ncenter_focused = \"on_overflow\"");
    mac.open([1, 2, 3]);
    mac.act("window-focus-left");
    assert_eq!(mac.x(3), MIDDLE, "two halves fit");
    mac.act("window-set-primary-extent 0.7");
    let w = mac.frames[&2].w;
    assert_eq!(mac.x(2), LEFT + ((1600.0 - w) / 2.0).round(), "0.7 and 0.5 do not");
    mac.act("window-set-primary-extent 0.5");
    assert_eq!((mac.x(2), mac.x(3)), (LEFT, MIDDLE), "and fit again");
}

#[test]
fn column_center_may_leave_the_strips_range() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("column-focus-first");
    mac.act("column-center");
    assert_eq!(mac.x(1), 410.0);
    mac.act("window-focus-right");
    assert_eq!(mac.focused, Some(2));
    assert!(mac.on_screen(2));
}

// ---- Stacks ---------------------------------------------------------------------------------------------------------------

#[test]
fn consume_and_expel_restore_the_width() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.act("window-set-primary-extent 0.3");
    let narrow = mac.frames[&2].w;
    mac.act("window-consume-or-expel-left");
    assert_eq!(mac.frames[&1], Rect::new(410.0, 33.0, HALF, 438.0));
    assert_eq!(mac.frames[&2], Rect::new(410.0, 479.0, HALF, 438.0));
    mac.act("window-focus-up");
    assert_eq!(mac.focused, Some(1));
    mac.act("window-focus 2");
    mac.act("window-consume-or-expel-right");
    assert_eq!((mac.frames[&2].w, mac.frames[&1].h), (narrow, 884.0));
}

#[test]
fn a_stack_remembers_its_row() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-focus 2");
    mac.act("window-consume-left");
    mac.act("window-focus-right");
    assert_eq!(mac.focused, Some(3));
    mac.act("window-focus-left");
    assert_eq!(mac.focused, Some(2));
    mac.act("window-focus-up");
    mac.act("window-focus-right");
    mac.act("window-focus-left");
    assert_eq!(mac.focused, Some(1));
}

#[test]
fn consume_from_pulls_the_neighbor_in_and_keeps_focus() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-focus 2");
    mac.act("window-consume-from-right");
    mac.act("window-consume-from-left");
    assert_eq!(mac.focused, Some(2));
    let ys: Vec<_> = [2, 1, 3].map(|id| mac.frames[&id].y).to_vec();
    assert!(ys.is_sorted(), "{ys:?}");
    assert_eq!(mac.frames[&3].bottom(), 917.0);
}

#[test]
fn stacked_heights_adjust_and_respect_minimums() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.act("window-consume-left");
    mac.act("window-set-secondary-extent 0.75");
    assert_eq!((mac.frames[&1].h, mac.frames[&2].h), (219.0, 657.0));
    mac.minimums.insert(1, (0.0, 300.0));
    mac.act("window-modify-secondary-extent +0.05");
    assert_eq!((mac.frames[&1].h, mac.frames[&2].h), (300.0, 576.0));
}

// ---- Moving and closing -----------------------------------------------------------------------------------------------------

#[test]
fn moving_a_column_keeps_it_focused_and_visible() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.act("column-move-to-first");
    assert_eq!((mac.focused, mac.x(4), mac.x(1)), (Some(4), LEFT, MIDDLE));
    mac.act("column-move-right");
    assert_eq!((mac.x(1), mac.x(4)), (LEFT, MIDDLE));
}

#[test]
fn swapping_exchanges_places_but_not_widths_of_columns() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.act("window-set-primary-extent 0.3");
    mac.act("window-swap-left");
    assert_eq!(mac.focused, Some(2));
    assert!(mac.x(2) < mac.x(1));
    assert_eq!(mac.frames[&2].w, HALF);
}

#[test]
fn closing_moves_focus_to_a_neighbor() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.act("window-focus 2");
    mac.act("window-focus 3");
    mac.close(3);
    assert_eq!(mac.focused, Some(2), "of two neighbors, the one used last");
    mac.close(2);
    assert!(mac.focused == Some(4) || mac.focused == Some(1));
    assert_eq!((mac.x(1), mac.x(4)), (LEFT, MIDDLE));
}

#[test]
fn closing_a_column_left_of_the_view_leaves_the_view_alone() {
    let mut mac = Mac::new("");
    mac.open(1..=5);
    let before = (mac.x(4), mac.x(5));
    mac.log.clear();
    mac.close(1);
    assert_eq!((mac.x(4), mac.x(5)), before);
    assert!(!mac.log.iter().any(|e| matches!(e, Effect::Place { id: 4 | 5, .. })), "not even for a moment");
}

// ---- Swipes --------------------------------------------------------------------------------------------------------------

/// Swipes sideways by `units` over `seconds`, then lets go.
fn swipe(mac: &mut Mac, units: f64, seconds: f64) {
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    let steps = (seconds * 120.0).round();
    for _ in 0..steps as usize {
        mac.run(1.0 / 120.0);
        mac.send(Event::SwipeMove { dx: units / steps, dy: 0.0 });
    }
    mac.send(Event::SwipeEnd { cancelled: false });
}

#[test]
fn the_strip_follows_the_fingers() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.act("column-focus-first");
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    mac.send(Event::SwipeMove { dx: -20.0, dy: 2.0 });
    mac.send(Event::SwipeMove { dx: -280.0, dy: 0.0 });
    // 300 of 1200 units is a quarter of the 1600 point viewport.
    assert_eq!(mac.x(1), LEFT - 400.0);
    mac.send(Event::SwipeMove { dx: 300.0, dy: 0.0 });
    assert_eq!(mac.x(1), LEFT);
    // Past the start it resists.
    mac.send(Event::SwipeMove { dx: 1200.0, dy: 0.0 });
    assert!(mac.x(1) > LEFT && mac.x(1) < LEFT + 81.0, "{}", mac.x(1));
    mac.send(Event::SwipeEnd { cancelled: false });
    mac.settle();
    assert_eq!(mac.x(1), LEFT);
}

#[test]
fn a_swipe_snaps_to_columns_and_focuses_the_one_it_went_toward() {
    let mut mac = Mac::new("");
    mac.open(1..=6);
    mac.act("column-focus-first");
    swipe(&mut mac, -500.0, 0.6);
    mac.settle();
    let left = (1..=6).find(|id| mac.x(*id) == LEFT).expect("a column rests at the left edge");
    assert!(left > 1);
    assert_eq!(mac.focused, Some(left + 1), "the farther of the two visible columns");
    swipe(&mut mac, 3000.0, 0.3);
    mac.settle();
    assert_eq!((mac.focused, mac.x(1)), (Some(1), LEFT));
}

#[test]
fn a_flick_travels_farther_than_a_slow_drag() {
    let rest = |seconds: f64| {
        let mut mac = Mac::new("");
        mac.open(1..=12);
        mac.act("column-focus-first");
        swipe(&mut mac, -400.0, seconds);
        mac.settle();
        mac.focused.unwrap()
    };
    assert!(rest(0.05) > rest(2.0), "{} vs {}", rest(0.05), rest(2.0));
}

#[test]
fn a_release_carries_its_speed_without_a_jump() {
    let mut mac = Mac::new("[layout]\noffscreen_sliver = 1");
    mac.open(1..=8);
    mac.act("column-focus-first");
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    let mut steps = Vec::new();
    let mut last = mac.x(2);
    for i in 0..30 {
        mac.now += 1.0 / 120.0;
        if i < 12 {
            mac.send(Event::SwipeMove { dx: -20.0, dy: 0.0 });
        } else if i == 12 {
            mac.send(Event::SwipeEnd { cancelled: false });
        }
        let effects = mac.manager.tick(mac.now);
        mac.apply(effects);
        steps.push(last - mac.x(2));
        last = mac.x(2);
    }
    // 20 units are 26.7 points per frame while the fingers are down.
    assert!((steps[8] - 26.7).abs() < 1.0, "{steps:?}");
    let after = steps[13];
    assert!(after > 15.0 && after < 90.0, "{steps:?}");
}

#[test]
fn a_cancelled_swipe_goes_back() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    mac.send(Event::SwipeMove { dx: 400.0, dy: 0.0 });
    mac.send(Event::SwipeEnd { cancelled: true });
    mac.settle();
    assert_eq!((mac.focused, mac.x(3), mac.x(4)), (Some(4), LEFT, MIDDLE));
}

#[test]
fn a_vertical_swipe_switches_workspaces() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    for _ in 0..12 {
        mac.run(1.0 / 120.0);
        mac.send(Event::SwipeMove { dx: 1.0, dy: -20.0 });
    }
    mac.send(Event::SwipeEnd { cancelled: false });
    mac.settle();
    assert_eq!(mac.focused, None);
    assert!(mac.showing(1) <= 1.0);
}

#[test]
fn catching_a_moving_strip_does_not_jump() {
    let mut mac = Mac::new("[layout]\noffscreen_sliver = 1");
    mac.open(1..=6);
    mac.send(Event::Action(belinda::action::Action::ColumnFocusEnd(belinda::strip::Dir::Prev)));
    mac.run(0.06);
    let before: Vec<_> = (1..=6).filter(|id| mac.showing(*id) > 5000.0).map(|id| (id, mac.x(id))).collect();
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    mac.send(Event::SwipeMove { dx: 17.0, dy: 0.0 });
    for (id, x) in before {
        assert!((mac.x(id) - x).abs() < 24.0, "window {id} jumped from {x} to {}", mac.x(id));
    }
}

fn focus_requests(mac: &Mac) -> Vec<u32> {
    mac.log.iter().filter_map(|e| if let Effect::Focus(id) = e { Some(*id) } else { None }).collect()
}

#[test]
fn a_swipe_asks_for_focus_once_the_strip_has_all_but_arrived() {
    let mut mac = Mac::new("");
    mac.open(1..=6);
    mac.log.clear();
    swipe(&mut mac, 3000.0, 0.3);
    assert_eq!(focus_requests(&mac), Vec::<u32>::new(), "activating an application now would make its windows stall");
    while focus_requests(&mac).is_empty() {
        mac.run(1.0 / 120.0);
        assert!(mac.manager.next_tick().is_some(), "came to rest without asking for focus");
    }
    assert!((mac.x(1) - LEFT).abs() < 25.0);
    mac.settle();
    assert_eq!(focus_requests(&mac), [1]);
}

#[test]
fn focus_does_not_move_in_the_middle_of_the_next_swipe() {
    let mut mac = Mac::new("");
    mac.open(1..=6);
    mac.log.clear();
    swipe(&mut mac, 900.0, 0.3);
    mac.send(Event::SwipeBegin { x: 500.0, y: 500.0 });
    mac.run(1.0);
    assert_eq!(focus_requests(&mac), Vec::<u32>::new());
    mac.send(Event::SwipeEnd { cancelled: false });
    mac.settle();
    assert_eq!(focus_requests(&mac).len(), 1);
    assert_eq!(mac.manager.focused(), mac.focused);
}

#[test]
fn a_click_right_after_a_swipe_wins() {
    let mut mac = Mac::new("");
    mac.open(1..=6);
    mac.log.clear();
    swipe(&mut mac, 3000.0, 0.3);
    mac.send(Event::MouseDown);
    mac.user_focus(2);
    mac.send(Event::MouseUp { x: 1000.0, y: 400.0 });
    mac.settle();
    assert_eq!(focus_requests(&mac), Vec::<u32>::new());
    assert_eq!((mac.focused, mac.manager.focused()), (Some(2), Some(2)));
}
