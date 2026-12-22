//! Layer groups for the editor: named folders of elements, one level deep.
//! A group is just the `group` name its elements share, and the editor keeps
//! those elements next to each other in the drawing order. In a locked group
//! the elements always move together.

use crate::config::{view_count, Element};

/// Elements of a group, bottom-most first.
pub fn members(list: &[Element], name: &str) -> Vec<usize> {
    (0..list.len()).filter(|&i| !name.is_empty() && list[i].group == name).collect()
}

/// Group names, top-most first.
pub fn names(list: &[Element]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for e in list.iter().rev() {
        if !e.group.is_empty() && !v.contains(&e.group) {
            v.push(e.group.clone());
        }
    }
    v
}

pub fn group_locked(list: &[Element], name: &str) -> bool {
    members(list, name).iter().any(|&i| list[i].locked)
}

/// Is this element part of a locked group?
pub fn locked(list: &[Element], i: usize) -> bool {
    list.get(i).is_some_and(|e| group_locked(list, &e.group))
}

/// What a click on element `i` selects: itself, or its whole locked group.
pub fn unit(list: &[Element], i: usize) -> Vec<usize> {
    if locked(list, i) { members(list, &list[i].group) } else { vec![i] }
}

/// The selection plus the rest of every locked group it touches.
pub fn expand(list: &[Element], sel: &[usize]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for &i in sel {
        for j in unit(list, i) {
            if !out.contains(&j) {
                out.push(j);
            }
        }
    }
    out
}

/// Name of the group when the selection is exactly one whole group.
pub fn whole(list: &[Element], sel: &[usize]) -> Option<String> {
    let name = &list.get(*sel.first()?)?.group;
    let m = members(list, name);
    (!m.is_empty() && m.len() == sel.len() && m.iter().all(|i| sel.contains(i))).then(|| name.clone())
}

pub fn unique_name(list: &[Element], base: &str) -> String {
    let taken = |n: &str| list.iter().any(|e| e.group == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap()
}

/// Rebuilds the list in the given order; the selection follows its elements.
fn reorder(list: &mut Vec<Element>, sel: &mut [usize], order: &[usize]) {
    debug_assert_eq!(order.len(), list.len());
    let new: Vec<Element> = order.iter().map(|&i| list[i].clone()).collect();
    *list = new;
    for s in sel.iter_mut() {
        if let Some(p) = order.iter().position(|i| i == s) {
            *s = p;
        }
    }
}

/// Moves elements right above `anchor` (or to the bottom without one).
fn put_above(list: &mut Vec<Element>, sel: &mut [usize], moved: &[usize], anchor: Option<usize>) {
    let mut order: Vec<usize> = (0..list.len()).filter(|i| !moved.contains(i)).collect();
    let at = anchor.and_then(|a| order.iter().position(|&i| i == a)).map_or(0, |p| p + 1);
    let mut moved = moved.to_vec();
    moved.sort_unstable();
    order.splice(at..at, moved);
    reorder(list, sel, &order);
}

/// Top-most element of the block `i` belongs to, ignoring `moved`.
fn block_top(list: &[Element], i: usize, moved: &[usize]) -> usize {
    members(list, &list[i].group).into_iter().filter(|m| !moved.contains(m)).max().unwrap_or(i).max(i)
}

/// Makes every group contiguous (at its top-most element), its lock uniform
/// and its views consecutive (1, 2, 3...; a single view is no view at all).
pub fn gather(list: &mut Vec<Element>, sel: &mut [usize]) {
    for n in names(list) {
        let l = group_locked(list, &n);
        for i in members(list, &n) {
            list[i].locked = l;
        }
        let mut used: Vec<u32> = members(list, &n).iter().map(|&i| list[i].view).filter(|&v| v > 0).collect();
        used.sort_unstable();
        used.dedup();
        for i in members(list, &n) {
            let v = used.iter().position(|&u| u == list[i].view).map_or(0, |p| p as u32 + 1);
            list[i].view = if used.len() > 1 { v } else { 0 };
        }
    }
    let order: Vec<usize> = blocks(list).into_iter().flatten().collect();
    if order.iter().enumerate().any(|(a, &b)| a != b) {
        reorder(list, sel, &order);
    }
}

/// Loose elements and whole groups, bottom-most first.
pub fn blocks(list: &[Element]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for (i, e) in list.iter().enumerate() {
        if e.group.is_empty() {
            out.push(vec![i]);
        } else {
            let m = members(list, &e.group);
            if m.last() == Some(&i) {
                out.push(m);
            }
        }
    }
    out
}

/// Puts the selection in a new locked group. Returns its final name.
pub fn create(list: &mut Vec<Element>, sel: &mut [usize], base: &str) -> Option<String> {
    let moved: Vec<usize> = sel.to_vec();
    let top = *moved.iter().max()?;
    // Stay above whatever was just below the top-most element, and above the
    // rest of the group it came from.
    let below = (0..top).rev().find(|i| !moved.contains(i)).map(|i| block_top(list, i, &moved));
    let old = members(list, &list[top].group).into_iter().filter(|i| !moved.contains(i)).max();
    let anchor = below.max(old);
    for &i in &moved {
        list[i].group.clear();
        list[i].locked = false;
        list[i].view = 0;
    }
    let name = unique_name(list, base);
    for &i in &moved {
        list[i].group = name.clone();
        list[i].locked = true;
    }
    put_above(list, sel, &moved, anchor);
    gather(list, sel);
    Some(name)
}

/// Dissolves a group; its elements stay where they are.
pub fn dissolve(list: &mut [Element], name: &str) {
    for i in members(list, name) {
        list[i].group.clear();
        list[i].locked = false;
        list[i].view = 0;
    }
}

/// Moves elements into an existing group (on top), or out of theirs ("").
/// `view` is the card view they appear in, if the card has several.
pub fn assign(list: &mut Vec<Element>, sel: &mut [usize], moved: &[usize], name: &str, view: u32) {
    let Some(&first) = moved.first() else { return };
    let from = if name.is_empty() { list[first].group.clone() } else { name.to_string() };
    let anchor = members(list, &from).into_iter().filter(|i| !moved.contains(i)).max();
    let lock = !name.is_empty() && group_locked(list, name);
    let view = if view_count(list, name) > 1 { view } else { 0 };
    for &i in moved {
        list[i].group = name.to_string();
        list[i].locked = lock;
        list[i].view = view;
    }
    if anchor.is_some() {
        put_above(list, sel, moved, anchor);
    }
    gather(list, sel);
}

/// Drop in the layer list: a loose element lands right above `target` and
/// joins its group; a whole group lands above the target's block.
pub fn drop_on(list: &mut Vec<Element>, sel: &mut [usize], moved: &[usize], target: usize, is_group: bool) {
    if moved.contains(&target) || target >= list.len() || moved.iter().any(|&i| i >= list.len()) {
        return;
    }
    let anchor = if is_group { block_top(list, target, moved) } else { target };
    if !is_group {
        let name = list[target].group.clone();
        let (lock, view) = (group_locked(list, &name), list[target].view);
        for &i in moved {
            list[i].group = name.clone();
            list[i].locked = lock;
            list[i].view = view;
        }
    }
    put_above(list, sel, moved, Some(anchor));
    gather(list, sel);
}

/// One step up or down: an element inside its group, a loose element or a
/// whole group (`is_group`) past the neighbouring block.
pub fn step(list: &mut Vec<Element>, sel: &mut [usize], i: usize, up: bool, is_group: bool) {
    let swap = |v: &mut Vec<Vec<usize>>, p: usize| {
        let q = if up { p + 1 } else { p.wrapping_sub(1) };
        if q < v.len() {
            v.swap(p, q);
        }
    };
    let mut b = blocks(list);
    let Some(p) = b.iter().position(|m| m.contains(&i)) else { return };
    if is_group || list[i].group.is_empty() {
        swap(&mut b, p);
    } else {
        let mut inner: Vec<Vec<usize>> = b[p].iter().map(|&k| vec![k]).collect();
        let k = b[p].iter().position(|&k| k == i).unwrap();
        swap(&mut inner, k);
        b[p] = inner.concat();
    }
    reorder(list, sel, &b.concat());
}

/// Group names for elements about to be pasted. Copies of some elements of a
/// group stay in it; a copy of a whole group becomes a group of its own.
pub fn adopt(list: &[Element], items: &mut [Element]) {
    for n in names(items) {
        let ours = members(list, &n);
        let theirs = members(items, &n);
        let part = theirs.len() < ours.len() && (theirs.len() == 1 || theirs.iter().all(|&i| ours.iter().any(|&j| list[j] == items[i])));
        let lock = group_locked(list, &n);
        let name = if part { n } else { unique_name(list, &n) };
        for i in theirs {
            items[i].group = name.clone();
            if part {
                items[i].locked = lock;
            }
        }
    }
}

/// Adds a view to a card, starting as a copy of view `from`. The first time,
/// the card's box stays in every view, the rest becomes view 1 and dots show
/// which view is open. Returns the new view and its elements.
pub fn add_view(list: &mut Vec<Element>, name: &str, from: u32) -> Option<(u32, Vec<usize>)> {
    let m = members(list, name);
    let (&first, &top) = (m.first()?, m.last()?);
    let mut n = view_count(list, name);
    let mut copies: Vec<Element> = Vec::new();
    if n < 2 {
        n = 1;
        let card = (list[first].is_card() && m.len() > 1).then(|| list[first].clone());
        for &i in &m {
            list[i].view = u32::from(card.is_none() || i != first);
        }
        if let Some(c) = card {
            let (w, h) = (60.0, 6.0);
            copies.push(Element { kind: "pages".into(), x: c.x + (c.w - w) / 2.0, y: c.y + c.h - 14.0, w, h, view: 0, group: c.group, locked: c.locked, ..Default::default() });
        }
    }
    let from = from.clamp(1, n);
    let fresh = copies.len();
    copies.extend(m.iter().filter(|&&i| list[i].view == from).map(|&i| Element { view: n + 1, ..list[i].clone() }));
    let added = copies.len();
    list.splice(top + 1..top + 1, copies);
    Some((n + 1, (top + 1 + fresh..top + 1 + added).collect()))
}

/// Deletes a view and what only it showed. The last one left becomes the card.
pub fn remove_view(list: &mut Vec<Element>, name: &str, view: u32) {
    list.retain(|e| e.group != name || e.view != view);
    gather(list, &mut []);
    if view_count(list, name) < 2 {
        list.retain(|e| e.group != name || e.kind != "pages");
    }
}

/// A readable group name: the highest text without sensor values.
pub fn title(list: &[Element], idx: &[usize]) -> Option<String> {
    idx.iter()
        .map(|&i| &list[i])
        .filter(|e| e.kind == "text" && !e.text.contains('{') && e.text.chars().any(char::is_alphabetic))
        .min_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal))
        .map(|e| e.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(28).collect())
}

/// Groups every card (a box with things drawn on it) with its contents.
/// Elements that already have a group are left alone. Returns new groups.
pub fn by_cards(list: &mut Vec<Element>, sel: &mut [usize], bounds: &[[f32; 4]], screen: f32, fallback: &str) -> usize {
    let n = list.len().min(bounds.len());
    let area = |b: &[f32; 4]| b[2] * b[3];
    let inside = |a: &[f32; 4], b: &[f32; 4]| {
        let (cx, cy) = (a[0] + a[2] / 2.0, a[1] + a[3] / 2.0);
        cx >= b[0] && cx <= b[0] + b[2] && cy >= b[1] && cy <= b[1] + b[3] && area(a) <= area(b)
    };
    let mut cards: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..n {
        if !list[i].group.is_empty() {
            continue;
        }
        if let Some(c) = cards.iter_mut().rev().find(|c| inside(&bounds[i], &bounds[c.0])) {
            c.1.push(i);
        } else if list[i].is_card() && area(&bounds[i]) < screen * 0.8 {
            cards.push((i, vec![i]));
        }
    }
    let mut made = 0;
    for (_, m) in cards.iter().filter(|c| c.1.len() > 1) {
        let name = unique_name(list, &title(list, m).unwrap_or_else(|| fallback.to_string()));
        for &i in m {
            list[i].group = name.clone();
            list[i].locked = true;
        }
        made += 1;
    }
    gather(list, sel);
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "a", "b:G" (group G), "c:G!" (group G, locked).
    fn list(spec: &str) -> Vec<Element> {
        spec.split_whitespace()
            .map(|s| {
                let locked = s.ends_with('!');
                let (t, g) = s.trim_end_matches('!').split_once(':').unwrap_or((s, ""));
                Element { text: t.into(), group: g.into(), locked, ..Default::default() }
            })
            .collect()
    }

    fn show(l: &[Element]) -> String {
        l.iter()
            .map(|e| format!("{}{}{}{}", e.text, if e.group.is_empty() { "" } else { ":" }, e.group, if e.locked { "!" } else { "" }))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn locked_groups_select_as_one() {
        let l = list("a b:G! c:G! d:H e:H");
        assert_eq!(unit(&l, 1), vec![1, 2]);
        assert_eq!(unit(&l, 3), vec![3]);
        assert_eq!(expand(&l, &[2, 0]), vec![1, 2, 0]);
        assert_eq!(whole(&l, &[4, 3]).as_deref(), Some("H"));
        assert_eq!(whole(&l, &[3]), None);
        assert_eq!(whole(&l, &[0]), None);
    }

    #[test]
    fn create_keeps_order_and_selection() {
        let mut l = list("a b c d");
        let mut sel = vec![0, 2];
        assert_eq!(create(&mut l, &mut sel, "G").as_deref(), Some("G"));
        assert_eq!(show(&l), "b a:G! c:G! d");
        assert_eq!(sel, vec![1, 2]);
    }

    #[test]
    fn create_from_part_of_a_group_stays_above_it() {
        let mut l = list("card:G x:G y:G top");
        let mut sel = vec![1];
        create(&mut l, &mut sel, "G");
        assert_eq!(show(&l), "card:G y:G x:G 2! top");
        assert_eq!(sel, vec![2]);
    }

    #[test]
    fn leaving_a_group_does_not_hide_the_element_behind_it() {
        let mut l = list("card:G! x:G! y:G! top");
        let mut sel = vec![1];
        assign(&mut l, &mut sel, &[1], "", 1);
        assert_eq!(show(&l), "card:G! y:G! x top");
        assign(&mut l, &mut sel, &[3], "G", 1);
        assert_eq!(show(&l), "card:G! y:G! top:G! x");
        assert_eq!(sel, vec![3]);
    }

    #[test]
    fn steps_move_blocks_or_stay_inside() {
        let mut l = list("a b:G c:G d");
        let mut sel = vec![1, 2];
        step(&mut l, &mut sel, 1, true, true);
        assert_eq!(show(&l), "a d b:G c:G");
        assert_eq!(sel, vec![2, 3]);
        step(&mut l, &mut sel, 3, true, false); // already the top of its group
        assert_eq!(show(&l), "a d b:G c:G");
        step(&mut l, &mut sel, 0, false, false); // already at the bottom
        step(&mut l, &mut sel, 1, true, false); // loose element over the group
        assert_eq!(show(&l), "a b:G c:G d");
    }

    #[test]
    fn dropping_layers() {
        let mut l = list("a b:G! c:G! d:H e:H");
        let mut sel = vec![0];
        drop_on(&mut l, &mut sel, &[0], 1, false);
        assert_eq!(show(&l), "b:G! a:G! c:G! d:H e:H");
        drop_on(&mut l, &mut sel, &[0, 1, 2], 3, true);
        assert_eq!(show(&l), "d:H e:H b:G! a:G! c:G!");
        assert_eq!(sel, vec![3]);
    }

    #[test]
    fn copies() {
        let l = list("b:G! c:G!");
        let mut all = l.clone();
        adopt(&l, &mut all);
        assert_eq!(show(&all), "b:G 2! c:G 2!");
        let mut one = list("c:G");
        adopt(&l, &mut one);
        assert_eq!(show(&one), "c:G!");
    }

    #[test]
    fn scattered_groups_are_gathered() {
        let mut l = list("a:G! b c:G");
        gather(&mut l, &mut []);
        assert_eq!(show(&l), "b a:G! c:G!");
    }

    #[test]
    fn card_views() {
        let mut l = list("card:G! a:G! b:G! top");
        l[0].kind = "rect".into();
        let (v, new) = add_view(&mut l, "G", 1).unwrap();
        let views = |l: &[Element]| l.iter().map(|e| format!("{}{}", if e.kind == "pages" { "dots" } else { &e.text }, e.view)).collect::<Vec<_>>().join(" ");
        assert_eq!((v, new), (2, vec![4, 5]));
        assert_eq!(views(&l), "card0 a1 b1 dots0 a2 b2 top0");
        assert_eq!(add_view(&mut l, "G", 2).unwrap(), (3, vec![6, 7]));
        // Removing one renumbers the rest; the last one stops being a view.
        remove_view(&mut l, "G", 1);
        assert_eq!(views(&l), "card0 dots0 a1 b1 a2 b2 top0");
        remove_view(&mut l, "G", 1);
        assert_eq!(views(&l), "card0 a0 b0 top0");
        assert!(l[..3].iter().all(|e| e.group == "G" && e.locked));
    }

    #[test]
    fn cards_with_their_contents() {
        let mut l = list("card CPU x other lone");
        l[0].kind = "rect".into();
        l[3].kind = "rect".into();
        let b = [[0.0, 0.0, 100.0, 100.0], [10.0, 10.0, 20.0, 10.0], [50.0, 50.0, 10.0, 10.0], [200.0, 0.0, 100.0, 100.0], [400.0, 0.0, 10.0, 10.0]];
        l[1].y = 10.0;
        l[2].y = 50.0;
        assert_eq!(by_cards(&mut l, &mut [], &b, 1024.0 * 600.0, "Group"), 1);
        assert_eq!(show(&l), "card:CPU! CPU:CPU! x:CPU! other lone");
    }
}
