#![forbid(unsafe_code)]

mod json;
mod notifications;

pub use notifications::{NotificationRule, NotificationTrigger};

use json::{Object, Value};
use std::{collections::BTreeSet, fmt};

/// Relative to the user's Application Support directory on macOS.
pub const SETTINGS_PATH: &str = "GHOrchestrator/settings.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    owner: String,
    name: String,
}

impl Repository {
    pub fn new(owner: &str, name: &str) -> Option<Self> {
        let (owner, name) = (owner.trim(), name.trim());
        let valid = |component: &str| {
            !component.is_empty()
                && !component.contains('/')
                && !component.chars().any(char::is_whitespace)
        };
        (valid(owner) && valid(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn parse(name: &str) -> Option<Self> {
        let (owner, name) = name.split_once('/')?;
        Self::new(owner, name)
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    pub fn id(&self) -> String {
        self.full_name().to_lowercase()
    }

    fn decode(value: &Value) -> Option<Self> {
        let fields = object(value)?;
        Self::new(string(fields.get("owner")?)?, string(fields.get("name")?)?)
    }

    fn encode(&self) -> Value {
        Value::Object(Object::from([
            ("owner".into(), Value::String(self.owner.clone())),
            ("name".into(), Value::String(self.name.clone())),
        ]))
    }
}

macro_rules! stock_enum {
    ($name:ident { $($variant:ident => $raw:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl $name {
            fn parse(value: &str) -> Option<Self> {
                match value {
                    $($raw => Some(Self::$variant),)+
                    _ => None,
                }
            }

            fn encode(self) -> Value {
                Value::String(match self { $(Self::$variant => $raw,)+ }.into())
            }
        }
    };
}

stock_enum!(Category { Authored => "mine", ReviewRequested => "reviewRequested" });
stock_enum!(OpenDestination { Browser => "browser", InApp => "inApp" });
stock_enum!(PullRequestSort {
    Title => "title",
    CreatedNewestFirst => "createdNewestFirst",
    CreatedOldestFirst => "createdOldestFirst",
});
stock_enum!(RepositorySort {
    ModifiedNewestFirst => "lastModifiedNewestFirst",
    ModifiedOldestFirst => "lastModifiedOldestFirst",
    NameAscending => "nameAscending",
    NameDescending => "nameDescending",
    TeamAscending => "teamAscending",
    TeamDescending => "teamDescending",
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryLimits {
    pub search: u8,
    pub review_threads: u8,
    pub review_comments: u8,
    pub check_contexts: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryLimit {
    Search,
    ReviewThreads,
    ReviewComments,
    CheckContexts,
}

impl QueryLimit {
    fn spec(self) -> (&'static str, i64, i64) {
        match self {
            Self::Search => ("graphQLSearchResultLimit", 10, 100),
            Self::ReviewThreads => ("graphQLReviewThreadLimit", 10, 100),
            Self::ReviewComments => ("graphQLReviewThreadCommentLimit", 5, 20),
            Self::CheckContexts => ("graphQLCheckContextLimit", 15, 100),
        }
    }

    fn decode(self, fields: &Object) -> Result<u8, SettingsError> {
        let (key, default, max) = self.spec();
        Ok(field(fields, key, default, integer)?.clamp(1, max) as u8)
    }
}

/// The candidate's readable preferences. Deferred settings stay in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub repositories: Vec<Repository>,
    pub notification_rules: Vec<NotificationRule>,
    pub category: Category,
    pub focus: Option<String>,
    pub pull_request_sort: PullRequestSort,
    pub repository_sort: RepositorySort,
    pub open_destination: OpenDestination,
    pub polling_seconds: u16,
    pub hide_dock_icon: bool,
    pub start_at_login: bool,
    pub automatically_check_for_updates: bool,
    pub query_limits: QueryLimits,
}

impl Settings {
    fn decode(fields: &Object) -> Result<Self, SettingsError> {
        let repositories = field(fields, REPOSITORIES, vec![], |value| {
            array(value)?.iter().map(Repository::decode).collect()
        })?;
        let repositories = deduplicate_repositories(repositories);
        let notification_rules = field(fields, RULES, vec![], |value| {
            array(value)?.iter().map(NotificationRule::decode).collect()
        })?;
        Ok(Self {
            notification_rules: normalize_rules(notification_rules, &repositories),
            repositories,
            category: field(fields, CATEGORY, Category::Authored, |value| {
                let name = string(value)?;
                if name == "all" {
                    Some(Category::ReviewRequested)
                } else {
                    Category::parse(name)
                }
            })?,
            focus: field(fields, FOCUS, None, |value| {
                Some(Repository::parse(string(value)?).map(|repository| repository.id()))
            })?,
            pull_request_sort: field(fields, PR_SORT, PullRequestSort::Title, |value| {
                PullRequestSort::parse(string(value)?)
            })?,
            repository_sort: field(
                fields,
                REPO_SORT,
                RepositorySort::ModifiedNewestFirst,
                |value| RepositorySort::parse(string(value)?),
            )?,
            open_destination: field(fields, DESTINATION, OpenDestination::Browser, |value| {
                OpenDestination::parse(string(value)?)
            })?,
            polling_seconds: field(fields, POLLING, 60, integer)?.clamp(15, 900) as u16,
            hide_dock_icon: field(fields, DOCK, false, boolean)?,
            start_at_login: field(fields, LOGIN, false, boolean)?,
            automatically_check_for_updates: field(fields, UPDATES, true, boolean)?,
            query_limits: QueryLimits {
                search: QueryLimit::Search.decode(fields)?,
                review_threads: QueryLimit::ReviewThreads.decode(fields)?,
                review_comments: QueryLimit::ReviewComments.decode(fields)?,
                check_contexts: QueryLimit::CheckContexts.decode(fields)?,
            },
        })
    }
}

/// A single candidate-owned edit. Repositories removed by the user lose their
/// watches, while chart selections are retained for stock reinstall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsChange {
    Repositories(Vec<Repository>),
    NotificationRules(Vec<NotificationRule>),
    Category(Category),
    Focus(Option<Repository>),
    PullRequestSort(PullRequestSort),
    RepositorySort(RepositorySort),
    OpenDestination(OpenDestination),
    PollingSeconds(i64),
    HideDockIcon(bool),
    StartAtLogin(bool),
    AutomaticallyCheckForUpdates(bool),
    QueryLimit(QueryLimit, i64),
}

const REPOSITORIES: &str = "observedRepositories";
const RULES: &str = "repositoryNotificationSettings";
const CATEGORY: &str = "dashboardPullRequestScope";
const FOCUS: &str = "dashboardFocusedRepositoryID";
const PR_SORT: &str = "pullRequestSortOrder";
const REPO_SORT: &str = "repositorySortOrder";
const DESTINATION: &str = "pullRequestOpenDestination";
const POLLING: &str = "pollingIntervalSeconds";
const DOCK: &str = "hideDockIcon";
const LOGIN: &str = "startAtLogin";
const UPDATES: &str = "automaticallyCheckForUpdates";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    InvalidDocument,
    InvalidField(&'static str),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDocument => {
                formatter.write_str("settings must be a valid UTF-8 JSON object")
            }
            Self::InvalidField(key) => write!(formatter, "invalid saved setting {key}"),
        }
    }
}

impl std::error::Error for SettingsError {}

/// Stock JSON plus the candidate's decoded projection. Read once before giving
/// ownership to the frontend. A failed read must never become a writable default.
pub struct SettingsDocument {
    fields: Object,
    settings: Settings,
}

impl SettingsDocument {
    /// Use for a confirmed missing settings file.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SettingsError> {
        let fields = json::decode(bytes).ok_or(SettingsError::InvalidDocument)?;
        let settings = Settings::decode(&fields)?;
        Ok(Self { fields, settings })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Stock-compatible UTF-8 JSON. Formatting and order are insignificant.
    /// Untouched values (including opaque keys) retain their JSON semantics.
    pub fn encode(&self) -> Vec<u8> {
        json::encode(&self.fields)
    }

    /// Apply a typed change, returning whether the normalized preferences changed.
    pub fn apply(&mut self, change: SettingsChange) -> bool {
        let (key, value) = match change {
            SettingsChange::Repositories(items) => (
                REPOSITORIES,
                Value::Array(
                    deduplicate_repositories(items)
                        .iter()
                        .map(Repository::encode)
                        .collect(),
                ),
            ),
            SettingsChange::NotificationRules(rules) => (
                RULES,
                Value::Array(
                    normalize_rules(rules, &self.settings.repositories)
                        .iter()
                        .map(NotificationRule::encode)
                        .collect(),
                ),
            ),
            SettingsChange::Category(value) => (CATEGORY, value.encode()),
            SettingsChange::Focus(value) => (
                FOCUS,
                value.map_or(Value::Null, |value| Value::String(value.id())),
            ),
            SettingsChange::PullRequestSort(value) => (PR_SORT, value.encode()),
            SettingsChange::RepositorySort(value) => (REPO_SORT, value.encode()),
            SettingsChange::OpenDestination(value) => (DESTINATION, value.encode()),
            SettingsChange::PollingSeconds(value) => (POLLING, number(value.clamp(15, 900))),
            SettingsChange::HideDockIcon(value) => (DOCK, Value::Bool(value)),
            SettingsChange::StartAtLogin(value) => (LOGIN, Value::Bool(value)),
            SettingsChange::AutomaticallyCheckForUpdates(value) => (UPDATES, Value::Bool(value)),
            SettingsChange::QueryLimit(limit, value) => {
                let (key, _, max) = limit.spec();
                (key, number(value.clamp(1, max)))
            }
        };
        let previous = self.fields.insert(key.into(), value);
        let mut next =
            Settings::decode(&self.fields).expect("typed change encodes a valid setting");
        if next == self.settings {
            match previous {
                Some(value) => {
                    self.fields.insert(key.into(), value);
                }
                None => {
                    self.fields.remove(key);
                }
            }
            return false;
        }
        if key == REPOSITORIES {
            // Drop old rules from disk as well, so re-adding a repository
            // cannot silently restore a watch the user removed.
            let ids: BTreeSet<_> = next.repositories.iter().map(Repository::id).collect();
            let previous_ids: BTreeSet<_> = self
                .settings
                .repositories
                .iter()
                .map(Repository::id)
                .collect();
            if let Some(Value::Array(rules)) = self.fields.get_mut(RULES) {
                rules.retain(|rule| {
                    NotificationRule::decode(rule).is_some_and(|rule| {
                        ids.contains(&rule.repository_id)
                            && previous_ids.contains(&rule.repository_id)
                    })
                });
            }
            next.notification_rules
                .retain(|rule| previous_ids.contains(&rule.repository_id));
            if let Some(focus) = &next.focus
                && self
                    .settings
                    .repositories
                    .iter()
                    .any(|repo| repo.id() == *focus)
                && !ids.contains(focus)
            {
                next.focus = None;
                self.fields.remove(FOCUS);
            }
        }
        if self.fields.get(CATEGORY).and_then(string) == Some("all") {
            self.fields.insert(CATEGORY.into(), next.category.encode());
        }
        self.settings = next;
        true
    }
}

impl Default for SettingsDocument {
    fn default() -> Self {
        Self::decode(b"{}").expect("empty stock settings")
    }
}

fn deduplicate_repositories(repositories: Vec<Repository>) -> Vec<Repository> {
    let mut seen = BTreeSet::new();
    repositories
        .into_iter()
        .filter(|repo| seen.insert(repo.id()))
        .collect()
}

fn normalize_rules(
    mut rules: Vec<NotificationRule>,
    repositories: &[Repository],
) -> Vec<NotificationRule> {
    let allowed: BTreeSet<_> = repositories.iter().map(Repository::id).collect();
    let mut seen = BTreeSet::new();
    for rule in &mut rules {
        rule.normalize();
    }
    rules.retain(|rule| {
        allowed.contains(&rule.repository_id) && seen.insert(rule.repository_id.clone())
    });
    rules
}

fn field<T>(
    fields: &Object,
    key: &'static str,
    default: T,
    decode: impl FnOnce(&Value) -> Option<T>,
) -> Result<T, SettingsError> {
    match fields.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => decode(value).ok_or(SettingsError::InvalidField(key)),
    }
}

fn string(value: &Value) -> Option<&str> {
    match value {
        Value::String(value) => Some(value),
        _ => None,
    }
}

fn object(value: &Value) -> Option<&Object> {
    match value {
        Value::Object(value) => Some(value),
        _ => None,
    }
}

fn array(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Array(value) => Some(value),
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(value) => Some(*value),
        _ => None,
    }
}

fn integer(value: &Value) -> Option<i64> {
    let Value::Number(raw) = value else {
        return None;
    };
    if let Ok(value) = raw.parse() {
        return Some(value);
    }
    // Foundation accepts integral decimal and exponent forms. Avoid rounding
    // through f64 when checking the original literal near the i64 boundaries.
    let negative = raw.starts_with('-');
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    let shift = exponent
        .parse::<i64>()
        .ok()?
        .checked_sub(fraction.len().try_into().ok()?)?;
    let mut integral = if negative {
        String::from("-")
    } else {
        String::new()
    };
    if shift < 0 {
        let fraction_len = usize::try_from(shift.unsigned_abs()).ok()?;
        let split = digits.len().checked_sub(fraction_len)?;
        let (digits, remainder) = digits.split_at(split);
        if !remainder.bytes().all(|digit| digit == b'0') {
            return None;
        }
        integral.push_str(digits);
    } else {
        let zeroes = usize::try_from(shift).ok()?;
        if digits.len().checked_add(zeroes)? > 19 {
            return None;
        }
        integral.push_str(digits);
        integral.extend(std::iter::repeat_n('0', zeroes));
    }
    integral.parse().ok()
}

fn number(value: i64) -> Value {
    Value::Number(value.to_string())
}
