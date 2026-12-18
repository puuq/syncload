use serde::{Deserialize, Serialize};

use crate::platform::Result;

pub const POST_HEADER: &str = "X-SyncLoad-TikTok-Post";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Audience {
    PublicToEveryone,
    MutualFollowFriends,
    FollowerOfCreator,
    SelfOnly,
    #[serde(other)]
    Unknown,
}

impl Audience {
    pub fn supports_branded_content(self) -> bool {
        matches!(self, Self::PublicToEveryone | Self::MutualFollowFriends)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PublicToEveryone => "Everyone",
            Self::MutualFollowFriends => "Friends",
            Self::FollowerOfCreator => "Followers",
            Self::SelfOnly => "Only you",
            Self::Unknown => "Unavailable",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Creator {
    pub creator_username: String,
    pub creator_nickname: String,
    pub privacy_level_options: Vec<Audience>,
    pub comment_disabled: bool,
    pub duet_disabled: bool,
    pub stitch_disabled: bool,
    pub max_video_post_duration_sec: u32,
}

impl Creator {
    pub fn check_duration(&self, duration: f64) -> Result<()> {
        if !duration.is_finite() || duration <= 0.0 {
            return Err("Could not read the video's duration.".into());
        }
        if duration > f64::from(self.max_video_post_duration_sec) {
            return Err(format!(
                "This TikTok account allows videos up to {} seconds.",
                self.max_video_post_duration_sec
            ));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub struct DirectRequest {
    pub creator_username: String,
    pub duration: f64,
    pub post_info: PostInfo,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostInfo {
    pub title: String,
    pub privacy_level: Option<Audience>,
    pub disable_comment: bool,
    pub disable_duet: bool,
    pub disable_stitch: bool,
    pub brand_content_toggle: bool,
    pub brand_organic_toggle: bool,
    pub is_aigc: bool,
}

impl DirectRequest {
    pub fn validate(&self, creator: &Creator) -> Result<()> {
        if self.creator_username != creator.creator_username {
            return Err("The TikTok account changed. Review the post again.".into());
        }
        creator.check_duration(self.duration)?;
        let info = &self.post_info;
        let privacy = info
            .privacy_level
            .filter(|option| {
                *option != Audience::Unknown && creator.privacy_level_options.contains(option)
            })
            .ok_or("Choose an available TikTok audience.")?;
        if info.title.encode_utf16().count() > 2200 {
            return Err("TikTok captions can contain up to 2,200 UTF-16 units.".into());
        }
        if info.brand_content_toggle && !privacy.supports_branded_content() {
            return Err(format!(
                "Choose Everyone or Friends for branded content. Current audience is {}.",
                privacy.label()
            ));
        }
        if (!info.disable_comment && creator.comment_disabled)
            || (!info.disable_duet && creator.duet_disabled)
            || (!info.disable_stitch && creator.stitch_disabled)
        {
            return Err("TikTok's interaction settings changed. Review the post again.".into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub struct StatusRequest {
    pub publish_id: String,
}

#[derive(Deserialize)]
pub struct PostStatus {
    pub status: String,
    pub fail_reason: Option<String>,
}
