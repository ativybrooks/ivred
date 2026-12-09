//! The optional My info password: the unlock prompt, the auto-lock, and
//! the Settings dialog that sets, changes or removes the password.
//!
//! My info is unlocked only when it is needed: when a document is opened
//! (to search it) or the My info editor is opened. Without the password
//! the app works as usual but doesn't search for My info, and the Marks
//! panel says so. Only the key derived from the password is kept, and
//! only until My info has gone unused for [`AUTO_LOCK`].

use super::IvredApp;
use crate::style;
use crate::widgets::{self, Kind, Severity};
use eframe::egui::{self, Align, Key as EguiKey, Layout, Margin, Pos2, Rect, RichText, Role, Sense, Vec2, WidgetInfo};
use ivred::detect::Registry;
use ivred::password::{self, Cost, Key, OpenError, Sealed};
use ivred::store::{self, MyInfoFile};
use ivred::tokens::{icon, radius, size, space, text};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// My info locks again after this long unused.
pub const AUTO_LOCK: Duration = Duration::from_secs(5 * 60);

pub const FORGET: &str =
    "If you forget this password, IVRed can't recover My info. You'll need to delete it and enter your details again.";

/// The My info password, when one is set.
pub enum Lock {
    /// No password.
    Off,
    /// Locked: the file as read, still encrypted. My info isn't searched.
    Locked(Sealed),
    /// Unlocked: the derived key (never the password), and when My info
    /// was last used, for the auto-lock.
    Open { key: Key, used: Instant },
}

/// What the unlock prompt was opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockFor {
    /// A document was just opened.
    Document,
    /// "Unlock and search again" in the Marks panel.
    SearchAgain,
    /// The My info editor.
    Editor,
}

pub struct UnlockPrompt {
    why: UnlockFor,
    password: Zeroizing<String>,
    error: Option<&'static str>,
    focus: bool,
    confirm_delete: bool,
}

impl UnlockPrompt {
    pub fn new(why: UnlockFor) -> Self {
        Self { why, password: field(), error: None, focus: true, confirm_delete: false }
    }
}

/// What the password dialog in Settings does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordAction {
    Set,
    Change,
    Remove,
}

pub struct PasswordForm {
    action: PasswordAction,
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    error: Option<String>,
    focus: bool,
}

impl PasswordForm {
    pub fn new(action: PasswordAction) -> Self {
        Self { action, current: field(), new: field(), again: field(), error: None, focus: true }
    }

    /// Screenshots: a new password typed twice, differently.
    #[cfg(feature = "harness")]
    pub fn shots() -> Self {
        let mut form = Self::new(PasswordAction::Set);
        form.new.push_str("fake-password-1");
        form.again.push_str("fake-password");
        form.focus = false;
        form
    }

    /// Everything filled in: the main button is enabled (the current
    /// password is checked when it is pressed).
    fn ready(&self) -> bool {
        let current = self.action == PasswordAction::Set || !self.current.is_empty();
        let new = self.action == PasswordAction::Remove
            || (self.new.chars().count() >= password::MIN_CHARS && *self.new == *self.again);
        current && new
    }
}

/// A password field's text, with room for the longest password, so typing
/// never moves it (leaving a copy behind) before it is wiped.
fn field() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(password::MAX_CHARS * 4))
}

const CURRENT: &str = "ivred-password-current";
const NEW: &str = "ivred-password-new";
const AGAIN: &str = "ivred-password-again";
const UNLOCK: &str = "ivred-password-unlock";

/// A labelled password field like Windows' own: a button at its right end
/// shows or hides the password, and "Caps Lock is on" shows under it
/// while it has focus. `hint` is a line under the field. Returns the
/// field's response.
fn password_field(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    secret: &mut String,
    focus: bool,
    caps: bool,
    hint: Option<&str>,
) -> egui::Response {
    let p = style::palette(ui.ctx());
    let id = egui::Id::unique(id);
    let reveal_id = id.with("reveal");
    let shown = ui.data(|d| d.get_temp::<bool>(reveal_id)).unwrap_or(false);
    let label = ui.label(label);
    // Room at the right for the button, so text never runs under it.
    let margin = Margin { left: 4, right: size::CONTROL_HEIGHT as i8, top: 2, bottom: 2 };
    let r = ui
        .add(
            egui::TextEdit::singleline(secret)
                .id(id)
                .password(!shown)
                .char_limit(password::MAX_CHARS)
                .desired_width(f32::INFINITY)
                .margin(margin),
        )
        .labelled_by(label.id);
    let side = r.rect.height();
    let rect = Rect::from_min_size(Pos2::new(r.rect.right() - side, r.rect.top()), Vec2::splat(side)).shrink(3.0);
    let name = if shown { "Hide password" } else { "Show password" };
    let eye = ui.interact(rect, id.with("eye"), Sense::click());
    if eye.hovered() {
        ui.painter().rect_filled(rect, radius::CONTROL, p.surface_hover);
    }
    let glyph = if shown { icon::HIDE } else { icon::REVEAL };
    let font = style::icon_font(ui.ctx(), text::ICON);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, font, p.text_secondary);
    eye.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if eye.on_hover_text(name).clicked() {
        ui.data_mut(|d| d.insert_temp(reveal_id, !shown));
        r.request_focus();
    }
    if focus {
        r.request_focus();
    }
    if let Some(hint) = hint {
        ui.label(RichText::new(hint).color(p.text_secondary).small());
    }
    // The field's own focus, also while another window is in front.
    if caps && ui.memory(|m| m.has_focus(r.id)) {
        ui.horizontal(|ui| {
            let font = style::icon_font(ui.ctx(), text::ICON);
            ui.label(RichText::new(icon::WARNING.to_string()).font(font).color(p.caution));
            ui.label(RichText::new("Caps Lock is on.").color(p.caution));
        });
    }
    ui.add_space(space::S);
    r
}

/// Enter pressed in `field`.
fn submitted(ui: &egui::Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(EguiKey::Enter))
}

/// Drops egui's state of the password fields (it keeps an undo history of
/// the text).
fn forget_fields(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        for id in [CURRENT, NEW, AGAIN, UNLOCK] {
            let id = egui::Id::unique(id);
            d.remove::<egui::text_edit::TextEditState>(id);
            d.remove::<bool>(id.with("reveal"));
        }
    });
}

impl IvredApp {
    /// Caps Lock, for the warning under password fields.
    fn caps_lock(&self) -> bool {
        #[cfg(feature = "harness")]
        if self.shots_caps {
            return true;
        }
        ivred::platform::caps_lock_on()
    }

    pub(super) fn protected(&self) -> bool {
        !matches!(self.lock, Lock::Off)
    }

    pub(super) fn locked(&self) -> bool {
        matches!(self.lock, Lock::Locked(_))
    }

    pub(super) fn key(&self) -> Option<&Key> {
        match &self.lock {
            Lock::Open { key, .. } => Some(key),
            _ => None,
        }
    }

    /// My info was just used: the auto-lock waits again.
    pub(super) fn touch_my_info(&mut self) {
        if let Lock::Open { used, .. } = &mut self.lock {
            *used = Instant::now();
        }
    }

    /// A scan is about to run on the open document: with My info locked it
    /// runs without it, and the Marks panel says so.
    pub(super) fn scanning(&mut self) {
        if self.locked() {
            self.my_info_skipped = true;
        } else {
            self.touch_my_info();
        }
    }

    /// A document was opened: with My info locked, ask for the password.
    pub(super) fn opened(&mut self) {
        if self.locked() {
            self.unlock = Some(UnlockPrompt::new(UnlockFor::Document));
        }
    }

    pub(super) fn ask_unlock(&mut self, why: UnlockFor) {
        self.unlock = Some(UnlockPrompt::new(why));
    }

    /// Locks My info after [`AUTO_LOCK`] unused. Not while the editor or a
    /// password dialog is open, or a document is still being read (its
    /// pages are searched as they arrive).
    pub(super) fn auto_lock(&mut self, ctx: &egui::Context) {
        let Lock::Open { used, .. } = &self.lock else { return };
        let busy = self.my_info_draft.is_some()
            || self.password_form.is_some()
            || self.live.is_some()
            || self.doc.as_ref().is_some_and(ivred::document::Document::analysing);
        if busy {
            self.touch_my_info();
            return;
        }
        let left = AUTO_LOCK.saturating_sub(used.elapsed());
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        self.lock_my_info();
    }

    /// Forgets the key and the entries. Marks already found in the open
    /// document stay; a later scan of it runs without My info, and the
    /// Marks panel says so.
    pub(super) fn lock_my_info(&mut self) {
        let Some(dir) = self.store_dir.clone() else { return };
        // The file is read again for the sealed data to unlock later.
        match store::load_my_info(&dir) {
            Ok(MyInfoFile::Locked(sealed)) => self.lock = Lock::Locked(sealed),
            Ok(MyInfoFile::Open(entries)) => {
                // Changed outside IVRed: no password any more.
                self.lock = Lock::Off;
                self.my_info = entries;
                self.registry = Registry::with_my_info(&self.my_info);
                return;
            }
            Err(e) => {
                self.lock = Lock::Off;
                self.my_info_error = Some(e.clone());
                self.error = Some(e);
            }
        }
        self.my_info.clear(); // wiped on drop
        self.registry = Registry::with_my_info(&self.my_info);
    }

    /// Opens My info with `password`. The entries are searched from now on.
    fn unlock_with(&mut self, password: &str) -> Result<(), &'static str> {
        let Lock::Locked(sealed) = &self.lock else { return Ok(()) };
        match store::unlock_my_info(sealed, password) {
            Ok((key, entries)) => {
                self.lock = Lock::Open { key, used: Instant::now() };
                self.my_info = entries;
                Ok(())
            }
            Err(OpenError::WrongPassword) => Err("That password isn't right."),
            Err(OpenError::Damaged) => Err("The My info file is damaged."),
        }
    }

    /// The "Unlock My info" prompt.
    pub(super) fn unlock_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.unlock.take() else { return };
        let p = self.look.palette;
        let caps = self.caps_lock();
        let (mut unlock, mut other, mut delete_all) = (false, false, false);
        let text = match prompt.why {
            UnlockFor::Document | UnlockFor::SearchAgain => {
                "My info is protected with a password. Enter it to search this document for your details too."
            }
            UnlockFor::Editor => "My info is protected with a password. Enter it to see and edit your entries.",
        };
        let other_label = match prompt.why {
            UnlockFor::Document => "Skip My info for this document",
            _ => "Cancel",
        };
        let id = egui::Id::unique("ivred-unlock");
        let ((), escape) = widgets::dialog(ctx, id, "Unlock My info", size::DIALOG_WIDTH, |d| {
            d.body(|ui| {
                ui.add(egui::Label::new(text).wrap());
                ui.add_space(space::M);
                let field = password_field(ui, UNLOCK, "Password", &mut prompt.password, prompt.focus, caps, None);
                prompt.focus = false;
                unlock |= submitted(ui, &field) && !prompt.password.is_empty();
                if let Some(e) = prompt.error {
                    ui.colored_label(p.critical, e);
                    ui.add_space(space::S);
                }
                ui.add_space(space::S);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Forgot it? IVRed can't recover My info. You can delete it and enter your details again.",
                        )
                        .weak(),
                    )
                    .wrap(),
                );
                if !prompt.confirm_delete && widgets::button(ui, None, "Delete My info…", Kind::DangerText).clicked()
                {
                    prompt.confirm_delete = true;
                }
            });
            d.footer(|ui| {
                if prompt.confirm_delete {
                    ui.colored_label(p.critical, "Delete every entry and the saved file?");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::dialog_button(ui, None, "Keep", Kind::Standard).clicked() {
                            prompt.confirm_delete = false;
                        }
                        delete_all = widgets::dialog_button(ui, None, "Delete everything", Kind::Danger).clicked();
                    });
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    other = widgets::dialog_button(ui, None, other_label, Kind::Standard).clicked();
                    let ready = !prompt.password.is_empty();
                    unlock |= ui
                        .add_enabled_ui(ready, |ui| widgets::dialog_button(ui, None, "Unlock", Kind::Accent))
                        .inner
                        .clicked();
                });
            });
        });
        if escape {
            if prompt.confirm_delete {
                prompt.confirm_delete = false;
            } else {
                other = true;
            }
        }
        if delete_all {
            forget_fields(ctx);
            self.delete_my_info();
            if prompt.why == UnlockFor::Editor {
                self.toggle_my_info();
            }
            return;
        }
        if unlock && !prompt.confirm_delete {
            match self.unlock_with(&prompt.password) {
                Ok(()) => {
                    forget_fields(ctx);
                    let found = self.apply_my_info();
                    match prompt.why {
                        UnlockFor::Editor => self.toggle_my_info(),
                        _ => {
                            self.info = Some(match found {
                                Some(n) => format!("My info unlocked. Searched the document again: {n} found."),
                                None => "My info unlocked.".into(),
                            });
                        }
                    }
                    return;
                }
                Err(e) => {
                    prompt.error = Some(e);
                    prompt.password.clear();
                    prompt.focus = true;
                }
            }
        }
        if other && !prompt.confirm_delete {
            forget_fields(ctx);
            return;
        }
        self.unlock = Some(prompt);
    }

    /// The Settings switch and "Change password…" (in the Privacy section).
    /// The password rows of the Privacy card in Settings.
    pub(super) fn password_settings(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        let usable = self.my_info_error.is_none() && self.shown_store_dir().is_some();
        let mut on = self.protected();
        let note = if self.protected() {
            "IVRed asks for it when you open a document or My info, and locks My info again after 5 minutes unused."
        } else {
            "My info is encrypted for your Windows user. With a password, someone using your Windows account \
             can't read it either."
        };
        let title = "Protect My info with a password";
        let switch = widgets::switch_width(ui);
        let changed = widgets::setting_row(ui, title, Some((note, p.text_secondary)), switch, |ui| {
            ui.add_enabled_ui(usable, |ui| widgets::switch(ui, &mut on, title)).inner.changed()
        });
        if changed {
            let action = if on { PasswordAction::Set } else { PasswordAction::Remove };
            self.password_form = Some(PasswordForm::new(action));
        }
        if self.protected() {
            widgets::card_divider(ui);
            let label = "Change password…";
            let width = widgets::button_width(ui, None, label);
            let about = "Pick a new password. My info is encrypted again with it.";
            let change = widgets::setting_row(ui, "Password", Some((about, p.text_secondary)), width, |ui| {
                widgets::button(ui, None, label, Kind::Standard).clicked()
            });
            if change {
                self.password_form = Some(PasswordForm::new(PasswordAction::Change));
            }
        }
    }

    /// Sets, changes or removes the password.
    pub(super) fn password_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.password_form.take() else { return };
        let p = self.look.palette;
        let caps = self.caps_lock();
        let (mut ok, mut cancel) = (false, false);
        let (title, button) = match form.action {
            PasswordAction::Set => ("Protect My info with a password", "Turn on"),
            PasswordAction::Change => ("Change the My info password", "Change password"),
            PasswordAction::Remove => ("Turn off the My info password", "Turn off"),
        };
        let id = egui::Id::unique("ivred-password");
        let ((), escape) = widgets::dialog(ctx, id, title, size::DIALOG_WIDTH, |d| {
            d.body(|ui| {
                let text = match form.action {
                    PasswordAction::Remove => "My info stays encrypted for your Windows user, without a password.",
                    _ => {
                        "IVRed asks for this password when you open a document or My info, and locks My info again \
                         after 5 minutes unused."
                    }
                };
                ui.add(egui::Label::new(text).wrap());
                ui.add_space(space::M);
                let mut focus = std::mem::take(&mut form.focus);
                let mut fields = Vec::new();
                if form.action != PasswordAction::Set {
                    fields.push(password_field(ui, CURRENT, "Current password", &mut form.current, focus, caps, None));
                    focus = false;
                }
                if form.action != PasswordAction::Remove {
                    let (new, again) = match form.action {
                        PasswordAction::Set => ("Password", "Confirm password"),
                        _ => ("New password", "Confirm new password"),
                    };
                    let hint = format!("At least {} characters.", password::MIN_CHARS);
                    fields.push(password_field(ui, NEW, new, &mut form.new, focus, caps, Some(&hint)));
                    let mismatch = !form.again.is_empty() && *form.new != *form.again;
                    let hint = mismatch.then_some("The passwords don't match.");
                    fields.push(password_field(ui, AGAIN, again, &mut form.again, false, caps, hint));
                }
                // Enter submits when the form is complete, else goes on to
                // the next field.
                if let Some(i) = fields.iter().position(|r| submitted(ui, r)) {
                    if form.ready() {
                        ok = true;
                    } else if let Some(next) = fields.get(i + 1) {
                        next.request_focus();
                    }
                }
                if let Some(e) = &form.error {
                    ui.colored_label(p.critical, e);
                    ui.add_space(space::S);
                }
                if form.action != PasswordAction::Remove {
                    ui.add_space(space::S);
                    widgets::info_bar(ui, Severity::Warning, None, FORGET, &[], false);
                }
            });
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = widgets::dialog_button(ui, None, "Cancel", Kind::Standard).clicked();
                    ok |= ui
                        .add_enabled_ui(form.ready(), |ui| widgets::dialog_button(ui, None, button, Kind::Accent))
                        .inner
                        .clicked();
                });
            });
        });
        if (cancel || escape) && !ok {
            forget_fields(ctx);
            return;
        }
        if ok {
            match self.apply_password(&form) {
                Ok(message) => {
                    forget_fields(ctx);
                    self.info = Some(message.into());
                    return;
                }
                Err(e) => {
                    form.error = Some(e);
                    form.focus = true;
                }
            }
        }
        self.password_form = Some(form);
    }

    /// Checks the form and saves My info with the new key (or none).
    /// Returns the confirmation to show.
    fn apply_password(&mut self, form: &PasswordForm) -> Result<&'static str, String> {
        if form.action != PasswordAction::Remove {
            if form.new.chars().count() < password::MIN_CHARS {
                return Err(format!("Use at least {} characters.", password::MIN_CHARS));
            }
            if *form.new != *form.again {
                return Err("The two passwords are different.".into());
            }
        }
        if form.action != PasswordAction::Set {
            let right = match &self.lock {
                Lock::Open { key, .. } => key.matches(&form.current),
                Lock::Locked(_) => {
                    let unlocked = self.unlock_with(&form.current).is_ok();
                    if unlocked {
                        self.apply_my_info();
                    }
                    unlocked
                }
                Lock::Off => false,
            };
            if !right {
                return Err("The current password isn't right.".into());
            }
        }
        let Some(dir) = self.store_dir.clone() else {
            return Err("My info can't be saved: Windows didn't say where the AppData folder is.".into());
        };
        let key = match form.action {
            PasswordAction::Remove => None,
            _ => Some(Key::new(&form.new, Cost::DEFAULT)?),
        };
        store::save_my_info(&dir, &self.my_info, key.as_ref())?;
        self.lock = match key {
            Some(key) => Lock::Open { key, used: Instant::now() },
            None => Lock::Off,
        };
        Ok(match form.action {
            PasswordAction::Set => "My info is now protected with a password.",
            PasswordAction::Change => "My info password changed.",
            PasswordAction::Remove => "My info password turned off.",
        })
    }

    /// The Marks panel's note when My info wasn't searched.
    pub(super) fn skipped_note(&mut self, ui: &mut egui::Ui) {
        if !(self.my_info_skipped && self.locked()) {
            return;
        }
        let out = widgets::info_bar(
            ui,
            Severity::Warning,
            None,
            "My info wasn't searched: it's locked.",
            &["Unlock and search again"],
            false,
        );
        if out.action.is_some() {
            self.ask_unlock(UnlockFor::SearchAgain);
        }
        ui.add_space(space::S);
    }

    /// Screenshots: My info protected and locked, with the fake entries
    /// sealed under a fake password.
    #[cfg(feature = "harness")]
    pub(super) fn shots_lock(&mut self) {
        let cheap = Cost { memory: 8 * 1024, passes: 1, lanes: 1 };
        let key = Key::new("fake password", cheap).expect("key");
        let bytes = password::seal(&store::encode_my_info(&crate::shots::fake_my_info()), &key).expect("seal");
        self.lock = Lock::Locked(Sealed::parse(&bytes).expect("sealed"));
        self.my_info.clear();
        self.registry = Registry::with_my_info(&self.my_info);
    }

    /// Screenshots: My info protected and unlocked.
    #[cfg(feature = "harness")]
    pub(super) fn shots_protect(&mut self) {
        let cheap = Cost { memory: 8 * 1024, passes: 1, lanes: 1 };
        let key = Key::new("fake password", cheap).expect("key");
        self.lock = Lock::Open { key, used: Instant::now() };
    }

    /// Screenshots: back to the fake entries without a password.
    #[cfg(feature = "harness")]
    pub(super) fn shots_unlock(&mut self) {
        self.unlock = None;
        self.password_form = None;
        self.my_info_skipped = false;
        if self.protected() {
            self.lock = Lock::Off;
            self.my_info = crate::shots::fake_my_info();
            self.registry = Registry::with_my_info(&self.my_info);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(action: PasswordAction, current: &str, new: &str, again: &str) -> PasswordForm {
        let mut f = PasswordForm::new(action);
        f.current.push_str(current);
        f.new.push_str(new);
        f.again.push_str(again);
        f
    }

    /// The main button stays disabled until the form is complete.
    #[test]
    fn password_forms_are_ready_only_when_complete() {
        use PasswordAction::*;
        assert!(!form(Set, "", "", "").ready());
        assert!(!form(Set, "", "fake-pass-1", "").ready(), "not confirmed");
        assert!(!form(Set, "", "fake-pass-1", "fake-pass-2").ready(), "different");
        assert!(!form(Set, "", "short", "short").ready(), "under 8 characters");
        assert!(form(Set, "", "fake-pass-1", "fake-pass-1").ready());
        assert!(!form(Change, "", "fake-pass-1", "fake-pass-1").ready(), "no current password");
        assert!(form(Change, "old-pass", "fake-pass-1", "fake-pass-1").ready());
        assert!(!form(Remove, "", "", "").ready());
        assert!(form(Remove, "old-pass", "", "").ready());
        // Characters, not bytes: eight accented letters are enough.
        assert!(form(Set, "", "àèìòùàèì", "àèìòùàèì").ready());
    }
}
