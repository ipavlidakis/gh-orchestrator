#![forbid(unsafe_code)]

//! Public release checks and explicit update preparation and installation.

mod release;

pub use release::{
    Asset, CheckError, Headers, METADATA_LIMIT, Offer, Release, Response, Validator,
};
use release::{ReleasePolicy, Resolution};

const STARTUP_DELAY: u64 = 5;
const DAILY_INTERVAL: u64 = 24 * 60 * 60;
const WAKE_FRESHNESS: u64 = 5 * 60;
const AUTOMATIC_RETRY: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    ReadyToInstall,
    Installing,
    CheckFailed(CheckError),
    DownloadFailed(String),
    InstallFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Check {
        id: u64,
        validator: Option<Validator>,
    },
    Download {
        id: u64,
        offer: Offer,
    },
    Install {
        id: u64,
    },
    Discard {
        id: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Manual,
    Automatic,
    AutomaticRetry,
}

struct Check {
    id: u64,
    trigger: Trigger,
    validator_sent: bool,
    retry_at: Option<u64>,
    retried: bool,
}

pub struct Updater {
    current: String,
    automatic: bool,
    next_regular: Option<u64>,
    automatic_retry: Option<u64>,
    last_attempt: Option<u64>,
    last_checked: Option<u64>,
    check: Option<Check>,
    preparation: Option<u64>,
    next_id: u64,
    policy: ReleasePolicy,
    /// The name parts of the files of this system, for an updater that only notifies.
    notice: Option<&'static [&'static str]>,
    offer: Option<Offer>,
    status: Status,
}

impl Updater {
    pub fn new(current: String, automatic: bool) -> Self {
        Self {
            current,
            automatic,
            next_regular: None,
            automatic_retry: None,
            last_attempt: None,
            last_checked: None,
            check: None,
            preparation: None,
            next_id: 0,
            policy: ReleasePolicy::default(),
            notice: None,
            offer: None,
            status: Status::Idle,
        }
    }

    /// An updater that only says that a newer version exists. It never
    /// downloads. It offers a release that has a file whose name holds one of
    /// the parts in `files`.
    pub fn notice(current: String, automatic: bool, files: &'static [&'static str]) -> Self {
        Self {
            notice: Some(files),
            ..Self::new(current, automatic)
        }
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    pub fn last_checked(&self) -> Option<u64> {
        self.last_checked
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    pub fn can_check(&self) -> bool {
        !matches!(
            self.status,
            Status::Checking | Status::Downloading | Status::ReadyToInstall | Status::Installing
        )
    }

    pub fn check_retry_at(&self, now: u64) -> Option<u64> {
        self.policy.throttle(now)
    }

    pub fn start(&mut self, now: u64) {
        self.next_regular
            .get_or_insert(now.saturating_add(STARTUP_DELAY));
    }

    pub fn set_automatic(&mut self, enabled: bool) {
        self.automatic = enabled;
        if !enabled {
            self.automatic_retry = None;
        }
    }

    pub fn next_deadline(&self) -> Option<u64> {
        [
            self.next_regular,
            self.policy.throttle_deadline(),
            self.automatic_retry,
            self.check.as_ref().and_then(|check| check.retry_at),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn tick(&mut self, now: u64) -> Option<Effect> {
        self.policy.expire_throttle(now);
        let regular = self.next_regular.is_some_and(|time| time <= now);
        if regular {
            self.next_regular = Some(now.saturating_add(DAILY_INTERVAL));
        }
        if let Some(check) = self
            .check
            .as_mut()
            .filter(|check| check.retry_at.is_some_and(|time| time <= now))
        {
            check.retry_at = None;
            let validator = self.policy.validator(now);
            check.validator_sent = validator.is_some();
            return Some(Effect::Check {
                id: check.id,
                validator,
            });
        }
        if self.automatic_retry.is_some_and(|time| time <= now) {
            self.automatic_retry = None;
            return self.begin_check(Trigger::AutomaticRetry, now);
        }
        if regular {
            return self.wake(now);
        }
        None
    }

    pub fn wake(&mut self, now: u64) -> Option<Effect> {
        if self.next_regular.is_none()
            || !self.automatic
            || self.automatic_retry.is_some()
            || self
                .last_attempt
                .is_some_and(|last| (last..last.saturating_add(WAKE_FRESHNESS)).contains(&now))
        {
            return None;
        }
        self.begin_check(Trigger::Automatic, now)
    }

    pub fn check_now(&mut self, now: u64) -> Option<Effect> {
        if let Some(check) = &mut self.check {
            check.trigger = Trigger::Manual;
            return None;
        }
        self.automatic_retry = None;
        self.begin_check(Trigger::Manual, now)
    }

    fn begin_check(&mut self, trigger: Trigger, now: u64) -> Option<Effect> {
        if !self.can_check() {
            return None;
        }
        if release::version_components(&self.current).is_none() {
            self.finish_check(
                trigger,
                Err(CheckError::Invalid(
                    "The installed app version is invalid.".into(),
                )),
                now,
            );
            return None;
        }
        if let Some(retry_at) = self.policy.throttle(now) {
            // A wake while the independent anonymous quota is blocked must not extend freshness.
            if trigger == Trigger::Manual {
                self.status = Status::CheckFailed(CheckError::Throttled { retry_at });
            }
            return None;
        }
        let id = self.id();
        let validator = self.policy.validator(now);
        self.check = Some(Check {
            id,
            trigger,
            validator_sent: validator.is_some(),
            retry_at: None,
            retried: false,
        });
        self.status = Status::Checking;
        Some(Effect::Check { id, validator })
    }

    pub fn checked(&mut self, id: u64, response: Result<Response, String>, now: u64) {
        let Some(mut check) = self.check.take() else {
            return;
        };
        if check.id != id || check.retry_at.is_some() {
            self.check = Some(check);
            return;
        }
        let resolution = match response {
            Ok(response) => self.policy.resolve(
                &self.current,
                self.notice,
                response,
                check.validator_sent,
                check.retried,
                now,
            ),
            Err(message) => Resolution::Checked(Err(CheckError::Transport(message))),
        };
        match resolution {
            Resolution::Checked(result) => self.finish_check(check.trigger, result, now),
            Resolution::RetryAt(retry_at) => {
                // Fence a late callback from the previous request, including in the short retry.
                check.id = self.id();
                check.retry_at = Some(retry_at);
                check.retried = true;
                self.check = Some(check);
            }
        }
    }

    fn finish_check(
        &mut self,
        trigger: Trigger,
        result: Result<Option<Offer>, CheckError>,
        now: u64,
    ) {
        self.last_attempt = Some(now);
        match result {
            Ok(offer) => {
                self.last_checked = Some(now);
                self.status = if offer.is_some() {
                    Status::Available
                } else {
                    Status::Current
                };
                self.offer = offer;
            }
            Err(error) => {
                if trigger == Trigger::Automatic
                    && self.automatic
                    && self.next_regular.is_some()
                    && error.transient()
                {
                    self.automatic_retry = Some(now.saturating_add(AUTOMATIC_RETRY));
                }
                self.status = if trigger != Trigger::Manual && self.offer.is_some() {
                    Status::Available
                } else {
                    Status::CheckFailed(error)
                };
            }
        }
    }

    pub fn download(&mut self) -> Option<Effect> {
        if !matches!(
            self.status,
            Status::Available | Status::DownloadFailed(_) | Status::InstallFailed(_)
        ) {
            return None;
        }
        // A notice has nothing to download.
        let offer = self
            .offer
            .clone()
            .filter(|offer| !offer.dmg.url.is_empty())?;
        let id = self.id();
        self.preparation = Some(id);
        self.status = Status::Downloading;
        Some(Effect::Download { id, offer })
    }

    pub fn downloaded(&mut self, id: u64, result: Result<(), String>) {
        if self.preparation != Some(id) || self.status != Status::Downloading {
            return;
        }
        self.status = match result {
            Ok(()) => Status::ReadyToInstall,
            Err(message) => {
                self.preparation = None;
                Status::DownloadFailed(message)
            }
        };
    }

    pub fn install(&mut self) -> Option<Effect> {
        if self.status != Status::ReadyToInstall {
            return None;
        }
        let id = self.preparation?;
        self.status = Status::Installing;
        Some(Effect::Install { id })
    }

    pub fn install_failed(&mut self, id: u64, message: String) {
        if self.preparation == Some(id) && self.status == Status::Installing {
            self.preparation = None;
            self.status = Status::InstallFailed(message);
        }
    }

    pub fn discard(&mut self) -> Option<Effect> {
        if self.status != Status::ReadyToInstall {
            return None;
        }
        self.status = Status::Available;
        self.preparation.take().map(|id| Effect::Discard { id })
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

#[cfg(test)]
mod tests;
