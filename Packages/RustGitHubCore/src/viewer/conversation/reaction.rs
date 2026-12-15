use crate::json::{Value, swift_integer};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional};

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReaction {
    pub content: ViewerReactionContent,
    pub viewer_has_reacted: bool,
    pub total_count: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerReactionContent {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Hooray,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl ViewerReactionContent {
    pub(crate) fn github_name(self) -> &'static str {
        match self {
            Self::ThumbsUp => "THUMBS_UP",
            Self::ThumbsDown => "THUMBS_DOWN",
            Self::Laugh => "LAUGH",
            Self::Hooray => "HOORAY",
            Self::Confused => "CONFUSED",
            Self::Heart => "HEART",
            Self::Rocket => "ROCKET",
            Self::Eyes => "EYES",
        }
    }

    fn decode(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "THUMBS_UP" => Some(Self::ThumbsUp),
            "THUMBS_DOWN" => Some(Self::ThumbsDown),
            "LAUGH" => Some(Self::Laugh),
            "HOORAY" => Some(Self::Hooray),
            "CONFUSED" => Some(Self::Confused),
            "HEART" => Some(Self::Heart),
            "ROCKET" => Some(Self::Rocket),
            "EYES" => Some(Self::Eyes),
            _ => None,
        }
    }
}

pub(crate) fn decode_reactions(
    node: &Value,
) -> Result<Option<Vec<ViewerReaction>>, ViewerReadError> {
    optional(node, "reactionGroups", Value::as_array)?
        .map(|groups| groups.iter().map(reaction).collect::<Result<_, _>>())
        .transpose()
}

fn reaction(value: &Value) -> Result<ViewerReaction, ViewerReadError> {
    Ok(ViewerReaction {
        content: field(value, "content", ViewerReactionContent::decode)?,
        viewer_has_reacted: field(value, "viewerHasReacted", Value::as_bool)?,
        total_count: field(
            field(value, "reactors", object)?,
            "totalCount",
            swift_integer,
        )?,
    })
}
