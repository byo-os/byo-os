//! How long someone who gets back in has to wait. Our server does the waiting, so only it knows, and we ask it to change that.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::number;
use byo_kit::{tr, trn};

use super::letters::trouble;
use super::{Service, now};
use crate::net::api::{Patience, PatienceChanged, Reply, Request, USUAL_WAIT, WAITS, refusals};

const KIND: &str = "recovery-wait";
const DAY: u64 = 86_400;

/// Also from the server, which could say anything
fn is_known(patience: &Patience) -> bool {
    let next = patience.next.map(|n| n.days);
    [Some(patience.days), next]
        .into_iter()
        .flatten()
        .all(|days| WAITS.contains(&days))
}

fn days(props: &[Prop]) -> Option<u8> {
    let days = number(props, "days")?;
    WAITS.into_iter().find(|w| f64::from(*w) == days)
}

fn text(days: u8) -> String {
    trn!("{count} day", "{count} days", days)
}

/// What the other devices tell people
fn news(patience: &Patience, now: u64) -> String {
    let what = match patience.next {
        // Rounded up, so that nobody thinks that there is less time.
        Some(next) => {
            let left = next.from.saturating_sub(now).div_ceil(DAY);
            // Translators: All three are such as “7 days”. The first two are how long someone has to wait.
            tr!(
                "It changes from {old} to {new} in {left}.",
                old = text(patience.days),
                new = text(next.days),
                left = trn!("{count} day", "{count} days", left)
            )
        }
        None => trn!(
            "It is {count} day now.",
            "It is {count} days now.",
            patience.days
        ),
    };
    tr!(
        "{what} If that wasn’t you, change it back in Settings, and look at your devices.",
        what
    )
}

impl Service {
    /// What is wrong with a wish, before anyone is asked for the password
    pub(super) fn check_recovery_wait(&self, props: &[Prop]) -> Result<(), &'static str> {
        match () {
            () if !self.is_ready() => Err("not-ready"),
            () if days(props).is_none() => Err("wrong"),
            () if self.is_shared() => Err("not-allowed"),
            () if self.own_server().is_none() => Err("no-server"),
            () if self.server.has_fixed_wait => Err("version"),
            () if self.kept.is_paused => Err("offline"),
            () => Ok(()),
        }
    }

    /// An older server goes on waiting for as long as it always has, and nobody should think otherwise.
    pub(super) fn refuse_recovery_wait(&self, seq: u64, why: &str) {
        let mut answer = vec![val("error", why)];
        if why == "version" {
            answer.push(val("days", USUAL_WAIT.to_string()));
        }
        self.respond(KIND, seq, &answer);
    }

    pub(super) fn set_recovery_wait(&mut self, seq: u64, props: &[Prop]) {
        // It may have changed while someone was asked.
        let wanted = self.check_recovery_wait(props).map(|()| days(props));
        let wanted = match wanted {
            Ok(Some(days)) => days,
            Ok(None) => return self.refuse_recovery_wait(seq, "wrong"),
            Err(why) => return self.refuse_recovery_wait(seq, why),
        };
        self.ask_own(
            Request::Patience { days: wanted },
            move |service, answer| {
                match answer {
                    Ok(Reply::Patience { patience }) if is_known(&patience) => {
                        service.take_patience(Some(patience));
                        service.respond(KIND, seq, &service.wait_props());
                    }
                    // Someone has got back in with this device, and none of the others has agreed yet.
                    Ok(Reply::Refused { why }) if why == refusals::DENIED => {
                        service.refuse_recovery_wait(seq, "unconfirmed");
                    }
                    other => service.refuse_recovery_wait(seq, trouble(&other)),
                }
            },
        );
    }

    /// The server says it each time that we ask for messages. Older ones don't.
    pub(super) fn take_patience(&mut self, patience: Option<Patience>) {
        let is_fixed = patience.is_none();
        let patience = patience.filter(is_known);
        if self.server.has_fixed_wait != is_fixed || self.kept.patience != patience {
            self.server.has_fixed_wait = is_fixed;
            self.kept.patience = patience;
            self.dirty.kept = true;
            self.dirty.shown = true;
        }
    }

    /// Another device of ours has changed it.
    pub(super) fn patience_changed(&mut self, changed: &PatienceChanged) {
        if !is_known(&changed.patience) {
            return;
        }
        let name = self.device(&changed.by).map(|d| d.name.clone());
        let name = name.unwrap_or_else(|| tr!("Another device").into());
        let title = tr!(
            "“{name}” changed how long recovering your account takes",
            name
        );
        let place = super::questions::settings("recovery");
        self.notify_about(&place, &title, &news(&changed.patience, now()));
    }

    /// For `link-account` and the answer
    pub(super) fn wait_props(&self) -> Vec<Prop> {
        let patience = self.kept.patience.unwrap_or_default().at(now());
        let mut props = vec![val(KIND, patience.days.to_string())];
        if let Some(next) = patience.next {
            props.push(val("recovery-wait-next", next.days.to_string()));
            props.push(val("recovery-wait-from", next.from.to_string()));
        }
        if self.server.has_fixed_wait {
            props.push(flag("recovery-wait-fixed"));
        }
        props
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::api::Shorter;

    #[test]
    fn only_some_can_be_chosen() {
        let chosen = |text: &str| days(&[val("days", text)]);
        assert_eq!(["0", "1", "14"].map(chosen), [Some(0), Some(1), Some(14)]);
        assert_eq!(["2", "-1", "0.5", "256", "x"].map(chosen), [None; 5]);
        assert_eq!(days(&[]), None);
        let strange = Patience {
            days: 200,
            next: None,
        };
        assert!(!is_known(&strange) && is_known(&Patience::default()));
    }

    #[test]
    fn what_others_hear() {
        let shorter = Patience {
            days: 3,
            next: Some(Shorter {
                days: 0,
                from: 3 * DAY,
            }),
        };
        assert!(news(&shorter, 10).starts_with("It changes from 3 days to 0 days in 3 days."));
        let longer = Patience::default().change(7, 0);
        assert!(news(&longer, 0).starts_with("It is 7 days now."));
    }

    #[test]
    fn never_sooner_than_before() {
        let time = |days: u8| u64::from(days) * DAY;
        // Whatever someone chooses in which order: at no moment, the wait ends sooner than it would have without it.
        for first in WAITS {
            for second in WAITS {
                for third in WAITS {
                    let begin = Patience {
                        days: first,
                        next: None,
                    };
                    let after = begin.change(second, 0).change(third, 60);
                    for now in [60, DAY, 5 * DAY, 20 * DAY] {
                        let end = now + time(after.at(now).days);
                        assert!(end >= time(first), "{first} {second} {third} {now}");
                    }
                }
            }
        }
    }
}
