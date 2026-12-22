---
status: proposed
date: 2026-12-18
superseded-by:
---

# ADR 0060: The side notch is an opt-in window of its own

## Context

Teams has no strip of unread chats at the screen edge. The side notch (Settings > General, "Show new chats at the screen edge") shows the faces of the newest chats with new messages on the right edge of the screen, with their unread count, and a click on a face opens that chat in a small popover to answer. It is an own feature under `GUARDRAILS.md`: it changes nothing in the account and nobody else can tell.

Options for where it lives:

1. Inside the main window, like the chat list. It would disappear with the window, which is the moment the notch is for.
2. A toast that stays. Toasts come and go per message; the notch shows the current state of the chat list.
3. Its own always-on-top window at the screen edge, like the call mini window.

Options for the popover: a reply field like the toast's, or the chat itself.

## Decision

The notch is its own pop-up window on the right screen edge (a layer surface on Wayland), off until turned on. It shows at most four chats, newest first, unread and not muted; channels stay out. It sits above or below the middle of the screen so it keeps clear of the corner the toasts stack up from.

The popover hosts the same conversation view as a popped-out chat (`ConversationView::in_popover`): messages, reactions, attachments and the composer all behave as in the main window. It drops the header's call buttons for room and adds a close button. It closes from its close button, from a second click on its face, or when it pops back into the main window; it does not close when it loses focus, because picking a file to attach would close it mid-reply.

On X11 a pop-up window (override-redirect) cannot take the keyboard, so the popover opens as a floating window there. On Wayland both are layer surfaces; a compositor without layer shell (GNOME, Niri) gets no notch, because a client cannot place a plain Wayland window and a loose window in the dock is worse than none.

The notch hides while notifications are quiet (do not disturb, paused) and while the user shares a screen, where the audience would see it. An open popover closes with it; its draft is saved, as on any close. Sharing a single window leaves both. It shows the chats of the org the main window shows, while toasts cover every loaded org.

A click on the face of a chat that already has a window brings that window forward instead of opening a second composer for the same draft: its pop-out, or the main window when it shows that chat. Two composers on one chat would each save their own text over the other's. For the same reason an open popover closes, and saves its draft, when its chat is selected in the main window or popped out.

## Consequences

The window opens at its size: when a face comes or goes, a new notch window replaces the old one. An open popover stays where it is meanwhile, so typing is not interrupted.

The notch follows the primary display, not the display the main window is on, and keeps to its usable area (less the taskbar or Dock). On Wayland the compositor centres the notch and the popover on the right edge, so the popover sits beside the notch rather than at its face.

System quiet hours (Focus Assist, macOS Focus) are not checked; they are read per toast, and the notch rechecks only every 30 seconds for what no event reports.

The notch does not hide while the main window is focused. Reading a chat there clears its face anyway.
