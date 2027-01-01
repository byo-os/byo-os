//! Asking `byo-devices` and others for something, and what comes of their answers.

use super::*;
use byo_kit::{tr, tr_later, tr_now};

impl Pages {
    pub(crate) fn ask(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, (asked, self.turn));
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    pub(crate) fn answer(&mut self, asked: Asked, turn: u64, props: &[Prop]) {
        let is_for_sheet = matches!(
            asked,
            Asked::Provider
                | Asked::Begun
                | Asked::InCloud
                | Asked::Created
                | Asked::Digits
                | Asked::SignedIn
                | Asked::Approved
                | Asked::Finished
                | Asked::Grouped { .. }
                | Asked::Helped(_)
                | Asked::HelpCode
                | Asked::TeamCode
                | Asked::Managed(_)
                | Asked::Passed
                | Asked::Lost
                | Asked::Server
        );
        // Someone has closed that sheet, and may have opened another one.
        if is_for_sheet && turn != self.turn {
            return;
        }
        let mut failed = error_of(props);
        let is_address = matches!(
            &self.sheet,
            Some(Sheet::SignIn { .. } | Sheet::Server { .. } | Sheet::Begin(_))
        );
        if is_for_sheet && is_address && get(props, "error") == Some("wrong") {
            // There is no code.
            failed = Some(tr!("This address can’t be used. Check it, then try again.").to_owned());
        }
        let why = get(props, "error").unwrap_or_default();
        let recovering = match (&self.sheet, why) {
            (Some(Sheet::Kit { .. }), "wrong") => Some(tr!(
                "These words are incorrect. Check them, then try again."
            )),
            (Some(Sheet::Kit { .. }), "unknown" | "no-server" | "no-address") => Some(tr!(
                "This server has no account for this recovery kit. Check its address, then try again."
            )),
            (Some(Sheet::Digits { .. }), "wrong" | "unknown" | "no-server" | "no-address") => Some(
                tr!("One of these addresses can’t be found. Check them, then try again."),
            ),
            _ => None,
        };
        if let (true, Some(why)) = (is_for_sheet, recovering) {
            failed = Some(why.to_owned());
        }
        if let (Some(Sheet::Server { invitation, .. }), "invitation") = (&mut self.sheet, why) {
            invitation.get_or_insert_default();
            self.focus_step();
        }
        match asked {
            Asked::Provider => {
                let host = model::clean(get(props, "host").unwrap_or_default());
                self.took_provider(match failed {
                    Some(why) => Err(why),
                    None if host.is_empty() => Err(words::error("")),
                    None => Ok((host, has(props, "invitation"))),
                });
            }
            Asked::Begun => self.took_account(failed),
            Asked::InCloud => self.took_cloud(failed),
            Asked::Created => match failed {
                None => return self.open_pair(true, ""),
                Some(why) => self.complain(why),
            },
            Asked::Kit { is_printed } => match failed {
                None => self.take_kit(props, is_printed),
                // Whoever has canceled it knows that.
                Some(_) if get(props, "error") == Some("cancelled") => {}
                Some(why) => self.tell(tr!("Can’t make a recovery kit"), &why),
            },
            Asked::Digits => {
                if let Some(Sheet::Digits {
                    digits,
                    error,
                    is_busy,
                    ..
                }) = &mut self.sheet
                {
                    let new = get(props, "digits").and_then(sheets::six_digits);
                    // If they take longer, the account says them later.
                    *is_busy = failed.is_none() && new.is_none();
                    *error = failed.unwrap_or_default();
                    if let Some(new) = new.filter(|_| error.is_empty()) {
                        *digits = new;
                    }
                }
            }
            Asked::Helped(name) => match failed {
                None => {
                    self.close_sheet();
                    let text = tr!(
                        "If nobody else helps, they may have to wait until they can use their account."
                    );
                    self.tell(&tr!("You’ve helped “{name}”", name), text);
                }
                Some(why) => self.complain(why),
            },
            Asked::SignedIn => {
                let wait = number(props, "wait").filter(|w| *w > self.now as f64);
                let is_code = matches!(&self.sheet, Some(Sheet::Code { .. }));
                match (failed, wait) {
                    (Some(_), _) if is_code && get(props, "error") == Some("expired") => {
                        self.complain(tr!("The code has expired. Sign in again.").to_owned());
                    }
                    (Some(why), _) => self.complain(why),
                    (None, Some(wait)) => {
                        let sheet = Sheet::Wait { until: wait as i64 };
                        self.open_sheet(sheet, "");
                    }
                    (None, None) if is_code => self.close_sheet(),
                    (None, None) => {
                        let digits = get(props, "digits").and_then(sheets::six_digits);
                        let is_new = matches!(&self.sheet, Some(Sheet::SignIn { .. }));
                        let invite = get(props, "invite").and_then(|i| i.rsplit(':').next());
                        let invite = invite.filter(|i| !i.is_empty()).map(str::to_owned);
                        // The other device can take a while, and the numbers are in the invite then.
                        if is_new && (digits.is_some() || invite.is_some()) {
                            let sheet = Sheet::Approve {
                                digits: digits.unwrap_or_default(),
                                invite,
                                is_confirmed: false,
                                error: String::new(),
                                is_busy: false,
                            };
                            self.open_sheet(sheet, "");
                            self.look_at_approval();
                            return self.draw();
                        }
                        if is_new && has(props, "waiting") {
                            // The days of waiting are over, and the account opens by itself.
                            return self.close_sheet();
                        }
                        let sheet = Sheet::Code {
                            typed: String::new(),
                            error: String::new(),
                            is_busy: false,
                        };
                        self.open_sheet(sheet, "");
                    }
                }
            }
            Asked::Finished | Asked::Server => match failed {
                None => self.close_sheet(),
                // Someone didn't enter the password of this device, and knows that.
                Some(_) if get(props, "error") == Some("cancelled") => self.complain(String::new()),
                Some(_) if is_about_allowed(props, &self.sheet) => {
                    self.complain(tr_now!(NOT_ALLOWED).to_owned());
                }
                Some(why) => self.complain(why),
            },
            Asked::Grouped { is_for_member } => match failed {
                None => {
                    let group = get(props, "group").and_then(|g| g.rsplit(':').next());
                    let group = group.unwrap_or_default().to_owned();
                    if is_for_member && !group.is_empty() {
                        if let Some(Sheet::Member(joining)) = &mut self.sheet {
                            joining.group = group;
                            joining.is_busy = false;
                        }
                        return self.choose_member("");
                    }
                    self.close_sheet();
                    if self.model.group(&group).is_some() {
                        self.turn_to(Place::Group(group));
                    }
                }
                Some(why) => self.complain(why),
            },
            Asked::Member(trusted) => match failed {
                None => {
                    if turn == self.turn {
                        self.close_sheet();
                    }
                    if let Some(person) = trusted {
                        let title = tr!("Can’t choose this person for recovery");
                        self.ask(LINK, "trust", &[val("person", person)], Asked::Other(title));
                    }
                }
                Some(_) if get(props, "error") == Some("cancelled") => self.complain(String::new()),
                Some(why) => self.complain(why),
            },
            Asked::Invited(turn) => {
                let invite = get(props, "invite")
                    .map(|i| i.rsplit(':').next().unwrap_or_default().to_owned());
                self.take_invite(turn, invite, failed);
            }
            Asked::Window(turn) => {
                let invite = get(props, "invite").filter(|_| failed.is_none());
                let invite = invite.and_then(|i| i.rsplit(':').next()).map(str::to_owned);
                self.took_window(turn, invite);
            }
            Asked::Named(turn) => {
                // Otherwise the invite goes on by itself.
                if let Some(why) = failed
                    && let Some(Sheet::Pair(pair)) = &mut self.sheet
                    && pair.turn == turn
                {
                    pair.is_busy = false;
                    pair.error = why;
                }
            }
            Asked::Approved => {
                if let Some(why) = failed {
                    if let Some(Sheet::Approve { is_confirmed, .. }) = &mut self.sheet {
                        *is_confirmed = false;
                    }
                    self.complain(why);
                }
            }
            Asked::Confirmed(turn, has_allowed) => {
                let failed = match has_allowed && is_refused(props) {
                    true => Some(tr_now!(NOT_ALLOWED).to_owned()),
                    false => failed,
                };
                if let Some(Sheet::Pair(pair)) = &mut self.sheet
                    && pair.turn == turn
                {
                    // Otherwise the other device still has to agree.
                    pair.is_busy &= failed.is_none();
                    pair.error = failed.unwrap_or_default();
                }
            }
            Asked::HelpCode | Asked::TeamCode => {
                let code = get(props, "code")
                    .map(model::clean)
                    .filter(|c| !c.is_empty());
                let is_for_team = matches!(asked, Asked::TeamCode);
                match (failed, code) {
                    (Some(_), _) if get(props, "error") == Some("cancelled") => {}
                    (Some(why), _) => self.complain(why),
                    (None, None) => self.complain(words::error("")),
                    (None, Some(code)) if is_for_team => {
                        self.open_sheet(Sheet::TeamCode(code), "");
                    }
                    (None, Some(code)) => {
                        if let Some(Sheet::GetHelp(help)) = &mut self.sheet {
                            help.code = code;
                        }
                    }
                }
            }
            Asked::Passed => {
                let invite = get(props, "invite").and_then(|i| i.rsplit(':').next());
                match (failed, invite.filter(|i| !i.is_empty())) {
                    (Some(why), _) => self.complain(why),
                    (None, None) => self.complain(words::error("")),
                    (None, Some(invite)) => {
                        let sheet = Sheet::Pass {
                            invite: invite.to_owned(),
                        };
                        self.open_sheet(sheet, "");
                    }
                }
            }
            Asked::Lost => {
                let is_canceled = get(props, "error") == Some("cancelled");
                if let Some(Sheet::Lost(lost)) = &mut self.sheet {
                    lost.is_busy = false;
                    if failed.is_none() {
                        return self.close_sheet();
                    }
                    lost.error = failed.filter(|_| !is_canceled).unwrap_or_default();
                }
            }
            Asked::Managed(device) => {
                if let Some(Sheet::Outcomes(_, all)) = &mut self.sheet
                    && let Some(outcome) = all.iter_mut().find(|o| o.device == device)
                {
                    let said = get(props, "text").unwrap_or_default();
                    outcome.result = Some(match failed {
                        Some(why) => Err(why),
                        None => Ok(byo_kit::out::clean(said, tasks::LONGEST)
                            .trim_end()
                            .to_owned()),
                    });
                }
            }
            Asked::Log => {
                let log = get(props, "log").and_then(tasks::read_log);
                self.log = Some(match (failed, log) {
                    (Some(why), _) => Err(why),
                    (None, Some(log)) => Ok(log),
                    (None, None) => Err(tr!(
                        "The service gave an answer that this app doesn’t understand."
                    )
                    .to_owned()),
                });
            }
            Asked::Grants(to) => {
                if self.subject().as_ref() == Some(&to) {
                    let json = get(props, "grants").filter(|_| failed.is_none());
                    self.grants = json.and_then(|json| Grants::read(&to, json));
                    self.has_no_grants = self.grants.is_none();
                } else if self.children().as_ref() == Some(&to) && failed.is_none() {
                    let json = get(props, "grants");
                    self.child_grants = json.and_then(|json| Grants::read(&to, json));
                }
            }
            Asked::Granted(to) => {
                if let Some(why) = failed {
                    self.tell(tr!("Can’t change what is allowed"), &why);
                }
                if self
                    .notices
                    .contains_key(to.strip_prefix("device:").unwrap_or_default())
                {
                    self.load_notices();
                }
                if [self.subject(), self.children()].contains(&Some(to)) {
                    self.load_grants();
                }
            }
            Asked::Notices(device) => {
                let to = format!("device:{device}");
                let json = get(props, "grants").filter(|_| failed.is_none());
                let grants = json.and_then(|json| Grants::read(&to, json));
                if let Some((grants, feature)) = grants.zip(features::find("notifications")) {
                    let is_on = grants.of(feature, &self.model).answer == Allow::Always;
                    self.notices.insert(device, is_on);
                }
            }
            Asked::Elsewhere => {
                if let Some(why) = failed {
                    self.tell(tr!("Can’t open this"), &why);
                }
            }
            Asked::Contacts(text) => self.take_contacts(&text, props),
            Asked::Photo(id) => {
                let data = get(props, "data").filter(|_| failed.is_none());
                let data = data.and_then(|d| BASE64_STANDARD.decode(d).ok());
                let picture = data.and_then(|d| byo_kit::icons::decode(&d, PHOTO));
                if let Some(picture) = picture {
                    let image = self.out.lock().upload(&picture);
                    self.photos.insert(id, Some(image));
                }
            }
            Asked::Other(title) => {
                let is_known = get(props, "error") == Some("cancelled");
                if let Some(why) = failed.filter(|_| !is_known) {
                    self.tell(title, &why);
                }
            }
        }
        self.draw();
    }

    /// Say in the sheet what went wrong.
    pub(crate) fn complain(&mut self, why: String) {
        if let Some((error, is_busy)) = self.sheet.as_mut().and_then(Sheet::status) {
            *error = why;
            *is_busy = false;
            return;
        }
        self.tell(tr!("Can’t make this change"), &why);
    }
}

const NOT_ALLOWED: &str =
    tr_later!("Can’t allow these things without asking. Clear the checkboxes, then try again.");

/// Whether the service has refused what was checked, and not the confirmation itself
fn is_refused(props: &[Prop]) -> bool {
    matches!(get(props, "error"), Some("wrong" | "not-allowed"))
}

fn is_about_allowed(props: &[Prop], sheet: &Option<Sheet>) -> bool {
    let has_allowed = matches!(sheet, Some(Sheet::Confirm { allow, .. }) if !allow.is_empty());
    has_allowed && is_refused(props)
}
