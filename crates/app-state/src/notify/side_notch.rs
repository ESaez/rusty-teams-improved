//! The side notch: a strip at the right screen edge with the faces of the chats that have new
//! messages, newest first. A click on a face opens that chat in a small popover next to it.
//! Own feature (GUARDRAILS "Own features"): local only, off until turned on in Settings.

use app_ui_kit::widgets::Unread;
use chrono::{DateTime, Utc};
use store::{ChatRecord, Sidebar};

use super::layout::Slot;
use super::platform::WorkArea;
use super::rules::Corner;
use crate::app_state::chat_title;
use crate::data::{Directory, unread_count};
use crate::sidebar_model::{AvatarSpec, avatar_for};

/// Most faces the notch shows; older unread chats stay in the chat list.
pub const MAX_FACES: usize = 4;
pub const NOTCH_WIDTH: f32 = 60.;
pub const FACE_SIZE: f32 = 40.;
pub const FACE_GAP: f32 = 12.;
/// Room above the first face and below the last one inside the notch body.
pub const BODY_PADDING: f32 = 12.;
/// The concave curves above and below the body that join it to the screen edge.
pub const EAR_RADIUS: f32 = 14.;
pub const BODY_RADIUS: f32 = 22.;
pub const POPOVER_WIDTH: f32 = 420.;
pub const POPOVER_HEIGHT: f32 = 560.;
/// Space between the popover and the notch.
pub const POPOVER_GAP: f32 = 8.;
/// Space between the popover and the top or bottom of the work area.
pub const POPOVER_MARGIN: f32 = 12.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotchEntry {
    pub chat_id: String,
    pub title: String,
    pub avatar: AvatarSpec,
    /// `Unread::None` only for the chat whose popover is open after it was read.
    pub unread: Unread,
    pub last_at: Option<DateTime<Utc>>,
}

/// The chats with new messages, newest first, at most `limit`. `keep` (the chat open in the
/// popover) stays in the list after it is read, so its face does not jump away mid-reply.
pub fn notch_entries(
    sidebar: &Sidebar,
    directory: &Directory,
    keep: Option<&str>,
    limit: usize,
) -> Vec<NotchEntry> {
    if limit == 0 {
        return Vec::new();
    }
    let mut chats: Vec<&ChatRecord> = sidebar
        .chats
        .iter()
        .filter(|chat| (chat.unread && !chat.muted) || keep == Some(chat.id.as_str()))
        .collect();
    chats.sort_by(|left, right| last_at(right).cmp(&last_at(left)));
    let kept_beyond_limit = keep.is_some_and(|keep| {
        chats
            .iter()
            .position(|chat| chat.id == keep)
            .is_some_and(|index| index >= limit)
    });
    if kept_beyond_limit {
        let kept = chats.remove(
            chats
                .iter()
                .position(|chat| Some(chat.id.as_str()) == keep)
                .expect("checked above"),
        );
        chats.truncate(limit - 1);
        chats.push(kept);
    } else {
        chats.truncate(limit);
    }
    let me = directory.me.as_ref();
    chats
        .into_iter()
        .map(|chat| NotchEntry {
            chat_id: chat.id.clone(),
            title: chat_title(chat),
            avatar: avatar_for(chat, me),
            unread: unread_of(chat, directory),
            last_at: last_at(chat),
        })
        .collect()
}

/// What a click on a chat's face does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceClick {
    /// The chat's popover is open: a second click closes it.
    ClosePopover,
    /// The chat has its own pop-out window: that comes forward.
    ShowPopOut,
    /// The main window shows the chat: it comes forward. A popover would be a second composer
    /// on the same chat, and the two would overwrite each other's draft.
    ShowMainWindow,
    OpenPopover,
}

pub fn face_click(
    chat_id: &str,
    open_popover: Option<&str>,
    has_pop_out: bool,
    main_window_chat: Option<&str>,
) -> FaceClick {
    if open_popover == Some(chat_id) {
        FaceClick::ClosePopover
    } else if has_pop_out {
        FaceClick::ShowPopOut
    } else if main_window_chat == Some(chat_id) {
        FaceClick::ShowMainWindow
    } else {
        FaceClick::OpenPopover
    }
}

fn last_at(chat: &ChatRecord) -> Option<DateTime<Utc>> {
    chat.preview_at.or(chat.last_message_at)
}

fn unread_of(chat: &ChatRecord, directory: &Directory) -> Unread {
    if !chat.unread {
        return Unread::None;
    }
    unread_count(directory, chat)
        .filter(|count| *count > 0)
        .map_or(Unread::Dot, Unread::Count)
}

/// Height of the notch body (without the ears) for `faces` faces, in logical pixels.
pub fn body_height(faces: usize) -> f32 {
    let faces = faces.max(1) as f32;
    2. * BODY_PADDING + faces * FACE_SIZE + (faces - 1.) * FACE_GAP
}

/// Height of the notch window: the body plus an ear above and below.
pub fn notch_height(faces: usize) -> f32 {
    body_height(faces) + 2. * EAR_RADIUS
}

/// Vertical centre of face `index` from the top of the notch window, in logical pixels.
pub fn face_centre(index: usize) -> f32 {
    EAR_RADIUS + BODY_PADDING + FACE_SIZE / 2. + index as f32 * (FACE_SIZE + FACE_GAP)
}

/// Where the notch's centre sits, as a share of the work area's height from the top: on the
/// right edge it keeps clear of the corner the toasts stack up from.
fn centre_ratio(toast_corner: Corner) -> f32 {
    match toast_corner {
        Corner::BottomRight => 0.4,
        Corner::TopRight => 0.6,
        Corner::TopLeft | Corner::BottomLeft => 0.5,
    }
}

/// The notch window, flush with the right edge of `area`, away from the toasts' corner.
pub fn notch_slot(area: WorkArea, faces: usize, toast_corner: Corner) -> Slot {
    let physical = |value: f32| (value * area.scale).round() as i32;
    let width = physical(NOTCH_WIDTH);
    let height = physical(notch_height(faces));
    let area_height = area.bottom - area.top;
    let centre = area.top + (area_height as f32 * centre_ratio(toast_corner)).round() as i32;
    let bottom = (area.bottom - height).max(area.top);
    Slot {
        x: area.right - width,
        y: (centre - height / 2).clamp(area.top, bottom),
        width,
        height,
    }
}

/// The popover left of the notch, centred on face `index` and kept inside `area`.
pub fn popover_slot(area: WorkArea, notch: Slot, index: usize) -> Slot {
    let physical = |value: f32| (value * area.scale).round() as i32;
    let width = physical(POPOVER_WIDTH);
    let margin = physical(POPOVER_MARGIN);
    let height = physical(POPOVER_HEIGHT).min(area.bottom - area.top - 2 * margin);
    let face_y = notch.y + physical(face_centre(index));
    let top = area.top + margin;
    let bottom = (area.bottom - margin - height).max(top);
    Slot {
        x: (notch.x - physical(POPOVER_GAP) - width).max(area.left),
        y: (face_y - height / 2).clamp(top, bottom),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use store::MemberRecord;

    use super::*;
    use crate::sidebar_model::Face;

    fn at(minute: u32) -> Option<DateTime<Utc>> {
        Some(Utc.with_ymd_and_hms(2026, 3, 2, 9, minute, 0).unwrap())
    }

    fn chat(id: &str, minute: u32, unread: bool) -> ChatRecord {
        ChatRecord {
            id: id.to_owned(),
            kind: "oneOnOne".to_owned(),
            member_summary: format!("Person {id}"),
            last_message_at: at(minute),
            unread,
            members: vec![MemberRecord {
                user_id: Some(format!("user-{id}")),
                display_name: format!("Person {id}"),
            }],
            ..Default::default()
        }
    }

    fn sidebar(chats: Vec<ChatRecord>) -> Sidebar {
        Sidebar {
            chats,
            teams: Vec::new(),
        }
    }

    fn ids(entries: &[NotchEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.chat_id.as_str()).collect()
    }

    #[test]
    fn shows_unread_chats_newest_first() {
        let sidebar = sidebar(vec![
            chat("old", 1, true),
            chat("read", 30, false),
            chat("new", 20, true),
            chat("middle", 10, true),
        ]);
        let entries = notch_entries(&sidebar, &Directory::default(), None, MAX_FACES);
        assert_eq!(ids(&entries), ["new", "middle", "old"]);
    }

    #[test]
    fn the_preview_time_orders_before_the_last_message_time() {
        let mut edited = chat("edited", 1, true);
        edited.preview_at = at(40);
        let sidebar = sidebar(vec![chat("recent", 30, true), edited]);
        let entries = notch_entries(&sidebar, &Directory::default(), None, MAX_FACES);
        assert_eq!(ids(&entries), ["edited", "recent"]);
    }

    #[test]
    fn muted_chats_stay_out() {
        let mut muted = chat("muted", 50, true);
        muted.muted = true;
        let sidebar = sidebar(vec![muted, chat("loud", 1, true)]);
        let entries = notch_entries(&sidebar, &Directory::default(), None, MAX_FACES);
        assert_eq!(ids(&entries), ["loud"]);
    }

    #[test]
    fn only_the_newest_chats_fit() {
        let chats = (0..6).map(|minute| chat(&format!("c{minute}"), minute, true));
        let entries = notch_entries(
            &sidebar(chats.collect()),
            &Directory::default(),
            None,
            MAX_FACES,
        );
        assert_eq!(ids(&entries), ["c5", "c4", "c3", "c2"]);
    }

    #[test]
    fn the_open_chat_stays_after_it_is_read() {
        let sidebar = sidebar(vec![chat("open", 5, false), chat("other", 1, true)]);
        let entries = notch_entries(&sidebar, &Directory::default(), Some("open"), MAX_FACES);
        assert_eq!(ids(&entries), ["open", "other"]);
        assert_eq!(entries[0].unread, Unread::None);
    }

    #[test]
    fn the_open_chat_takes_the_last_place_when_newer_chats_fill_the_notch() {
        let mut chats: Vec<ChatRecord> = (10..16)
            .map(|minute| chat(&format!("c{minute}"), minute, true))
            .collect();
        chats.push(chat("open", 1, false));
        let entries = notch_entries(&sidebar(chats), &Directory::default(), Some("open"), 3);
        assert_eq!(ids(&entries), ["c15", "c14", "open"]);
    }

    #[test]
    fn the_open_chat_just_past_the_limit_keeps_a_place() {
        let mut chats: Vec<ChatRecord> = (10..13)
            .map(|minute| chat(&format!("c{minute}"), minute, true))
            .collect();
        chats.push(chat("open", 1, false));
        let entries = notch_entries(&sidebar(chats), &Directory::default(), Some("open"), 3);
        assert_eq!(ids(&entries), ["c12", "c11", "open"]);
    }

    #[test]
    fn a_click_closes_the_open_popover_of_its_chat() {
        let click = face_click("a", Some("a"), true, Some("a"));
        assert_eq!(click, FaceClick::ClosePopover);
    }

    #[test]
    fn a_click_brings_the_chats_own_window_forward() {
        assert_eq!(face_click("a", None, true, None), FaceClick::ShowPopOut);
        assert_eq!(
            face_click("a", Some("b"), true, Some("a")),
            FaceClick::ShowPopOut
        );
    }

    #[test]
    fn a_click_on_the_chat_the_main_window_shows_brings_it_forward() {
        assert_eq!(
            face_click("a", Some("b"), false, Some("a")),
            FaceClick::ShowMainWindow
        );
    }

    #[test]
    fn a_click_opens_any_other_chat_in_the_popover() {
        assert_eq!(face_click("a", None, false, None), FaceClick::OpenPopover);
        assert_eq!(
            face_click("a", Some("b"), false, Some("b")),
            FaceClick::OpenPopover
        );
    }

    #[test]
    fn counts_come_from_the_directory_and_fall_back_to_a_dot() {
        let mut directory = Directory::default();
        directory.unread_counts.insert("counted".to_owned(), 3);
        let sidebar = sidebar(vec![chat("counted", 2, true), chat("dot", 1, true)]);
        let entries = notch_entries(&sidebar, &directory, None, MAX_FACES);
        assert_eq!(entries[0].unread, Unread::Count(3));
        assert_eq!(entries[1].unread, Unread::Dot);
    }

    #[test]
    fn a_one_on_one_shows_the_other_person() {
        let sidebar = sidebar(vec![chat("ana", 1, true)]);
        let entries = notch_entries(&sidebar, &Directory::default(), None, MAX_FACES);
        assert_eq!(
            entries[0].avatar,
            AvatarSpec::Single(Face {
                user_id: Some("user-ana".to_owned()),
                name: "Person ana".to_owned(),
            })
        );
        assert_eq!(entries[0].title, "Person ana");
    }

    fn area(scale: f32) -> WorkArea {
        WorkArea {
            left: 0,
            top: 0,
            right: (1920. * scale) as i32,
            bottom: (1080. * scale) as i32,
            scale,
        }
    }

    #[test]
    fn the_notch_sits_on_the_right_edge_centred() {
        let slot = notch_slot(area(1.), 2, Corner::TopLeft);
        assert_eq!(slot.x + slot.width, 1920);
        assert_eq!(slot.width, NOTCH_WIDTH as i32);
        assert_eq!(slot.height, notch_height(2) as i32);
        assert_eq!(slot.y, (1080 - slot.height) / 2);
    }

    #[test]
    fn the_notch_and_popover_stay_below_a_menu_bar() {
        let below_menu_bar = WorkArea {
            top: 40,
            bottom: 300,
            ..area(1.)
        };
        let notch = notch_slot(below_menu_bar, MAX_FACES, Corner::BottomRight);
        assert_eq!(notch.y, 40);
        let popover = popover_slot(below_menu_bar, notch, 0);
        assert_eq!(popover.y, 40 + POPOVER_MARGIN as i32);
        assert_eq!(popover.y + popover.height, 300 - POPOVER_MARGIN as i32);
    }

    #[test]
    fn the_notch_keeps_clear_of_the_toast_corner() {
        let centre = |corner| {
            let slot = notch_slot(area(1.), 4, corner);
            slot.y + slot.height / 2
        };
        let middle = centre(Corner::BottomLeft);
        assert!(centre(Corner::BottomRight) < middle);
        assert!(centre(Corner::TopRight) > middle);
    }

    #[test]
    fn the_notch_stays_on_a_tiny_screen() {
        let tiny = WorkArea {
            bottom: 200,
            ..area(1.)
        };
        let slot = notch_slot(tiny, MAX_FACES, Corner::BottomRight);
        assert_eq!(slot.y, 0);
    }

    #[test]
    fn the_notch_grows_with_its_faces_and_scales() {
        assert_eq!(
            body_height(3) - body_height(2),
            FACE_SIZE + FACE_GAP,
            "one more face adds one face and one gap"
        );
        assert_eq!(body_height(0), body_height(1));
        let scaled = notch_slot(area(2.), 1, Corner::BottomRight);
        assert_eq!(scaled.width, (NOTCH_WIDTH * 2.) as i32);
        assert_eq!(scaled.x + scaled.width, 3840);
    }

    #[test]
    fn the_popover_opens_left_of_the_notch_at_the_face() {
        let area = area(1.);
        let notch = notch_slot(area, 3, Corner::BottomRight);
        let popover = popover_slot(area, notch, 1);
        assert_eq!(popover.x + popover.width, notch.x - POPOVER_GAP as i32);
        let face_y = notch.y + face_centre(1) as i32;
        assert_eq!(popover.y + popover.height / 2, face_y);
    }

    #[test]
    fn the_popover_stays_inside_a_short_screen() {
        let short = WorkArea {
            bottom: 600,
            ..area(1.)
        };
        let notch = Slot {
            y: 520,
            ..notch_slot(short, 1, Corner::BottomRight)
        };
        let popover = popover_slot(short, notch, 0);
        assert_eq!(popover.y + popover.height, 600 - POPOVER_MARGIN as i32);
        let tiny = WorkArea {
            bottom: 400,
            ..area(1.)
        };
        let popover = popover_slot(tiny, notch_slot(tiny, 1, Corner::BottomRight), 0);
        let margin = POPOVER_MARGIN as i32;
        assert_eq!(popover.y, margin);
        assert_eq!(popover.y + popover.height, 400 - margin);
    }
}
