//! SWTOR Flash HUD conversation (dialog) state and AVM1 invoke helpers.

use crate::Value;

/// `as.HSLEnums.Enums.CNVTYPE_*` values from `ui_hud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ConversationType {
    Standard = 2,
    Expanded = 3,
    Comlink = 4,
}

/// `as.HSLEnums.Enums.CNV_FORCE_REWARD_TYPE_*` values from `ui_hud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ForceRewardType {
    None = 1,
    LightSide = 2,
    DarkSide = 3,
}

/// `as.HSLEnums.Enums.CNVSTATUS_*` values from `ui_hud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ConversationStatus {
    PlayingNode = 1,
    ShowingChoices = 2,
    Finished = 3,
}

/// One reply wedge on SWTOR's `ConversationResponse` wheel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogChoice {
    pub node_id: i64,
    pub text: String,
    pub index: i32,
    pub force_reward: ForceRewardType,
    pub disabled: bool,
    pub transaction: bool,
}

/// Complete snapshot of the active conversation pushed from OpenHero to `HudThread`.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogState {
    pub active: bool,
    pub cnv_type: ConversationType,
    pub player_id: f64,
    pub node_id: i64,
    pub speaker: String,
    pub subtitle: String,
    pub choices: Vec<DialogChoice>,
    pub send_immediately: bool,
    pub timer_seconds: f64,
    pub status: ConversationStatus,
    pub subtitle_color: String,
    pub subtitle_bg_color: String,
    pub subtitle_bg_alpha: f64,
}

impl Default for DialogState {
    fn default() -> Self {
        Self {
            active: false,
            cnv_type: ConversationType::Standard,
            player_id: 1001.0,
            node_id: 0,
            speaker: String::new(),
            subtitle: String::new(),
            choices: Vec::new(),
            send_immediately: true,
            timer_seconds: 0.0,
            status: ConversationStatus::PlayingNode,
            subtitle_color: "96E3FF".to_string(),
            subtitle_bg_color: "000000".to_string(),
            subtitle_bg_alpha: 0.0,
        }
    }
}

/// Build the `onConversationChoicesShow` invoke argument list for 2 or 3 choices.
///
/// `ConversationResponse.conversationChoicesShow` reads `arguments[0]` as `nodeNumber`
/// and `arguments[1]` as `m_numberOfChoices`, followed by `count * 5` choice args and
/// `sendResponseFlag`.
pub fn build_choices_args(
    node_id: i64,
    choices: &[DialogChoice],
    send_immediately: bool,
) -> Option<Vec<Value>> {
    if choices.is_empty() {
        return None;
    }
    let count = if choices.len() <= 2 { 2usize } else { 3usize };
    let mut args = Vec::with_capacity(3 + count * 5);
    args.push(Value::Number(node_id as f64));
    args.push(Value::Number(count as f64));
    for i in 0..count {
        if let Some(c) = choices.get(i) {
            args.push(Value::String(c.text.clone()));
            args.push(Value::Number(f64::from(c.index)));
            args.push(Value::Number(f64::from(c.force_reward as u8)));
            args.push(Value::Bool(c.disabled));
            args.push(Value::Bool(c.transaction));
        } else {
            args.push(Value::String(String::new()));
            args.push(Value::Number(-1.0));
            args.push(Value::Number(f64::from(ForceRewardType::None as u8)));
            args.push(Value::Bool(true));
            args.push(Value::Bool(false));
        }
    }
    args.push(Value::Bool(send_immediately));
    Some(args)
}
