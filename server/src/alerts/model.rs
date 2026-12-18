//! Alert wire types and their validation (part of the API contract,
//! `docs/api-alerts.md`).

use std::collections::{BTreeMap, HashMap};

use candela_model::{Symbol, Timeframe};
use candela_pine::{InputInfo, InputKind, LibraryPath, LineIndex, Lit, Program, TokenKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{error::FieldError, push::Channel};

/// Longest alert name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest message template, in characters (a notification body's limit).
pub const MAX_MESSAGE_CHARS: usize = crate::push::MAX_BODY_CHARS;
/// Largest Pine source, in bytes.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// Most bars of `moving_up` / `moving_down`.
pub const MAX_MOVE_BARS: u32 = 1000;
/// Most diagnostics reported for a script that does not compile.
const MAX_DIAGNOSTICS: usize = 5;

/// When an alert fires while its condition holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    /// The first time, then the alert stops (`triggered`).
    Once,
    /// At most once per bar, on the first update (tick or close) where it holds.
    OncePerBar,
    /// Only when a bar closes with the condition true.
    OncePerBarClose,
    /// At most once per minute, on any update.
    OncePerMinute,
}

impl Frequency {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::OncePerBar => "once_per_bar",
            Self::OncePerBarClose => "once_per_bar_close",
            Self::OncePerMinute => "once_per_minute",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Once,
            Self::OncePerBar,
            Self::OncePerBarClose,
            Self::OncePerMinute,
        ]
        .into_iter()
        .find(|f| f.as_str() == s)
    }
}

/// Lifecycle of an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertState {
    /// Evaluated on live data.
    Active,
    /// Stopped by the user, or by the server with an `error`.
    Paused,
    /// A `once` alert that fired.
    Triggered,
    /// Reached `expires_at`.
    Expired,
}

impl AlertState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Triggered => "triggered",
            Self::Expired => "expired",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Active, Self::Paused, Self::Triggered, Self::Expired]
            .into_iter()
            .find(|f| f.as_str() == s)
    }
}

pub fn channel_str(c: Channel) -> &'static str {
    match c {
        Channel::Ntfy => "ntfy",
        Channel::WebPush => "web_push",
        Channel::UnifiedPush => "unified_push",
        Channel::Email => "email",
    }
}

pub fn parse_channel(s: &str) -> Option<Channel> {
    Channel::ALL.into_iter().find(|c| channel_str(*c) == s)
}

/// What a Pine alert listens to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PineTrigger {
    /// One `alertcondition()` of the script, by id (source order from 0, as
    /// in `compilePine().alertConditions`).
    AlertCondition { id: u32 },
    /// Any `alert()` call; each call's own `freq` is applied by the script.
    AnyAlertCall,
}

/// The condition of an alert. Price conditions compare the alert
/// timeframe's `close` (the last price while a bar forms) with fixed levels;
/// "previous" means the previous bar's close, as `ta.cross` does in Pine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AlertCondition {
    /// `close` crosses `value` in either direction.
    Crossing { value: f64 },
    /// `close > value` and the previous close `<= value`.
    CrossingUp { value: f64 },
    /// `close < value` and the previous close `>= value`.
    CrossingDown { value: f64 },
    /// `close > value`.
    GreaterThan { value: f64 },
    /// `close < value`.
    LessThan { value: f64 },
    /// `close` inside `[lower, upper]` and the previous close outside.
    EnteringChannel { lower: f64, upper: f64 },
    /// `close` outside `[lower, upper]` and the previous close inside.
    ExitingChannel { lower: f64, upper: f64 },
    /// `close` at least `percent` % above the close `bars` bars ago.
    MovingUp { percent: f64, bars: u32 },
    /// `close` at least `percent` % below the close `bars` bars ago.
    MovingDown { percent: f64, bars: u32 },
    /// A Pine script run on the alert's symbol and timeframe.
    Pine {
        /// Pine v6 source (at most 64 KiB).
        source: String,
        /// Input values keyed by input id (`{"0": 14}`), as for `compilePine`;
        /// missing ids use the default.
        #[serde(default)]
        #[schema(value_type = Object)]
        inputs: BTreeMap<String, Value>,
        trigger: PineTrigger,
    },
}

impl AlertCondition {
    pub fn is_pine(&self) -> bool {
        matches!(self, Self::Pine { .. })
    }

    /// Closed bars a price condition needs before the current one.
    pub fn bars_needed(&self) -> usize {
        match self {
            Self::MovingUp { bars, .. } | Self::MovingDown { bars, .. } => *bars as usize,
            _ => 1,
        }
    }

    /// Short description for notification titles (`Crossing Up 100000`).
    pub fn describe(&self) -> String {
        match self {
            Self::Crossing { value } => format!("Crossing {value}"),
            Self::CrossingUp { value } => format!("Crossing Up {value}"),
            Self::CrossingDown { value } => format!("Crossing Down {value}"),
            Self::GreaterThan { value } => format!("Greater Than {value}"),
            Self::LessThan { value } => format!("Less Than {value}"),
            Self::EnteringChannel { lower, upper } => format!("Entering Channel {lower} – {upper}"),
            Self::ExitingChannel { lower, upper } => format!("Exiting Channel {lower} – {upper}"),
            Self::MovingUp { percent, bars } => format!("Moving Up {percent}% in {bars} bars"),
            Self::MovingDown { percent, bars } => format!("Moving Down {percent}% in {bars} bars"),
            Self::Pine { .. } => "Pine alert".to_owned(),
        }
    }
}

/// A compiled and checked Pine alert.
pub struct PineSpec {
    pub program: Program,
    pub inputs: BTreeMap<u32, Lit>,
    pub trigger: PineTrigger,
}

fn field(field: &'static str, message: impl Into<String>) -> FieldError {
    FieldError {
        field,
        message: message.into(),
    }
}

/// Checks a condition; Pine scripts are compiled (see [`compile_pine`]).
/// `libraries` are the sources of the libraries a Pine script imports
/// (`"owner/Name/version" -> source`, see [`crate::scripts::libraries`]).
pub fn validate_condition(
    c: &AlertCondition,
    libraries: &BTreeMap<String, String>,
) -> Result<Option<PineSpec>, Vec<FieldError>> {
    let finite = |v: f64, name: &'static str| {
        if v.is_finite() {
            Ok(())
        } else {
            Err(vec![field(name, "must be a finite number")])
        }
    };
    match c {
        AlertCondition::Crossing { value }
        | AlertCondition::CrossingUp { value }
        | AlertCondition::CrossingDown { value }
        | AlertCondition::GreaterThan { value }
        | AlertCondition::LessThan { value } => finite(*value, "condition.value").map(|()| None),
        AlertCondition::EnteringChannel { lower, upper }
        | AlertCondition::ExitingChannel { lower, upper } => {
            finite(*lower, "condition.lower")?;
            finite(*upper, "condition.upper")?;
            if lower >= upper {
                return Err(vec![field("condition.upper", "must be above `lower`")]);
            }
            Ok(None)
        }
        AlertCondition::MovingUp { percent, bars }
        | AlertCondition::MovingDown { percent, bars } => {
            if !percent.is_finite() || *percent <= 0.0 {
                return Err(vec![field("condition.percent", "must be above 0")]);
            }
            if !(1..=MAX_MOVE_BARS).contains(bars) {
                return Err(vec![field(
                    "condition.bars",
                    format!("must be between 1 and {MAX_MOVE_BARS}"),
                )]);
            }
            Ok(None)
        }
        AlertCondition::Pine {
            source,
            inputs,
            trigger,
        } => compile_pine(source, inputs, trigger, libraries).map(Some),
    }
}

/// Compiles a Pine alert: the source must compile, the trigger must exist
/// in the script and the inputs must fit the script's inputs. Imports are
/// resolved from `libraries` only (`"owner/Name/version" -> source`).
pub fn compile_pine(
    source: &str,
    inputs: &BTreeMap<String, Value>,
    trigger: &PineTrigger,
    libraries: &BTreeMap<String, String>,
) -> Result<PineSpec, Vec<FieldError>> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(vec![field(
            "condition.source",
            format!("at most {} KiB", MAX_SOURCE_BYTES / 1024),
        )]);
    }
    let resolver: HashMap<LibraryPath, String> = libraries
        .iter()
        .filter_map(|(p, s)| Some((LibraryPath::parse(p)?, s.clone())))
        .collect();
    let program = candela_pine::compile_with(source, &resolver).map_err(|diags| {
        let lines = LineIndex::new(source);
        diags
            .iter()
            .take(MAX_DIAGNOSTICS)
            .map(|d| {
                let at = lines.line_col(source, d.span.start);
                field(
                    "condition.source",
                    format!("{}:{}: {}", at.line, at.col, d.message),
                )
            })
            .collect::<Vec<_>>()
    })?;
    let info = program.info();
    let calls_alert = calls_alert(source);
    if info.alert_conditions.is_empty() && !calls_alert {
        return Err(vec![field(
            "condition.source",
            "the script has no alertcondition() and no alert() call",
        )]);
    }
    match trigger {
        PineTrigger::AlertCondition { id } => {
            if !info.alert_conditions.iter().any(|a| a.id == *id) {
                return Err(vec![field(
                    "condition.trigger.id",
                    format!(
                        "the script has {} alertcondition() call(s)",
                        info.alert_conditions.len()
                    ),
                )]);
            }
        }
        PineTrigger::AnyAlertCall => {
            if !calls_alert {
                return Err(vec![field(
                    "condition.trigger",
                    "the script never calls alert()",
                )]);
            }
        }
    }
    let inputs = parse_inputs(inputs, &info.inputs)?;
    Ok(PineSpec {
        program,
        inputs,
        trigger: trigger.clone(),
    })
}

/// Whether the source calls the built-in `alert()` (an `alert` identifier
/// followed by `(` and not preceded by `.`). Pine has no metadata for it.
fn calls_alert(source: &str) -> bool {
    let lexed = candela_pine::lex(source);
    lexed.tokens.windows(3).any(|w| {
        w[0].kind != TokenKind::Dot
            && w[1].kind == TokenKind::Ident
            && &source[w[1].span.start as usize..w[1].span.end as usize] == "alert"
            && w[2].kind == TokenKind::LParen
    }) || lexed
        .tokens
        .first()
        .zip(lexed.tokens.get(1))
        .is_some_and(|(a, b)| {
            a.kind == TokenKind::Ident
                && &source[a.span.start as usize..a.span.end as usize] == "alert"
                && b.kind == TokenKind::LParen
        })
}

fn parse_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(v << 8 | 0xFF),
        8 => Some(v),
        _ => None,
    }
}

/// A JSON input value as a literal of `kind` (same rules as the web build's
/// `compilePine` inputs).
fn input_lit(kind: InputKind, v: &Value) -> Option<Lit> {
    Some(match kind {
        InputKind::Int | InputKind::Time => {
            let f = v.as_f64()?;
            if f.fract() != 0.0 || !f.is_finite() || f.abs() > 9.0e15 {
                return None;
            }
            #[allow(clippy::cast_possible_truncation)]
            Lit::Int(f as i64)
        }
        InputKind::Float | InputKind::Price => Lit::Float(v.as_f64()?),
        InputKind::Bool => Lit::Bool(v.as_bool()?),
        InputKind::Str
        | InputKind::Source
        | InputKind::Timeframe
        | InputKind::Session
        | InputKind::Symbol
        | InputKind::TextArea => Lit::Str(v.as_str()?.to_owned()),
        InputKind::Color => Lit::Color(parse_color(v.as_str()?)?),
    })
}

/// Inputs keyed by input id; `null` means the default.
fn parse_inputs(
    raw: &BTreeMap<String, Value>,
    inputs: &[InputInfo],
) -> Result<BTreeMap<u32, Lit>, Vec<FieldError>> {
    let mut out = BTreeMap::new();
    for (key, v) in raw {
        let info = key
            .parse::<u32>()
            .ok()
            .and_then(|id| inputs.iter().find(|i| i.id == id))
            .ok_or_else(|| {
                vec![field(
                    "condition.inputs",
                    format!("the script has no input {key:?}"),
                )]
            })?;
        if v.is_null() {
            continue;
        }
        let lit = input_lit(info.kind, v).ok_or_else(|| {
            vec![field(
                "condition.inputs",
                format!("{v} does not fit input {} ({:?})", info.id, info.kind),
            )]
        })?;
        out.insert(info.id, lit);
    }
    Ok(out)
}

/// Parses `PROVIDER:TICKER`.
pub fn parse_symbol(raw: &str) -> Result<Symbol, Vec<FieldError>> {
    raw.parse::<Symbol>()
        .map_err(|_| vec![field("symbol", "expected PROVIDER:TICKER")])
}

/// Parses a timeframe in Pine notation.
pub fn parse_timeframe(raw: &str) -> Result<Timeframe, Vec<FieldError>> {
    raw.parse::<Timeframe>()
        .map_err(|_| vec![field("timeframe", "expected Pine notation, e.g. 1, 60, 1D")])
}

/// Checks the free-text fields.
pub fn validate_texts(name: &str, message: &str) -> Result<(), Vec<FieldError>> {
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(vec![field(
            "name",
            format!("at most {MAX_NAME_CHARS} characters"),
        )]);
    }
    if message.chars().count() > MAX_MESSAGE_CHARS {
        return Err(vec![field(
            "message",
            format!("at most {MAX_MESSAGE_CHARS} characters"),
        )]);
    }
    Ok(())
}

/// Channels without duplicates, in [`Channel::ALL`] order.
pub fn normalize_channels(channels: &[Channel]) -> Vec<Channel> {
    Channel::ALL
        .into_iter()
        .filter(|c| channels.contains(c))
        .collect()
}

/// Default channels of a new alert: every push channel and email (owner, Dec 2026).
/// Channels the user has not set up or turned off are skipped at delivery.
pub const DEFAULT_CHANNELS: [Channel; 4] = [
    Channel::Ntfy,
    Channel::WebPush,
    Channel::UnifiedPush,
    Channel::Email,
];

// ---- Views ----

/// An alert as the API returns it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AlertView {
    pub id: Uuid,
    /// Empty = a title is generated from the symbol and condition.
    pub name: String,
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    /// Pine notation.
    #[schema(example = "60")]
    pub timeframe: String,
    pub condition: AlertCondition,
    pub frequency: Frequency,
    /// Notification body template; empty = generated.
    pub message: String,
    pub channels: Vec<Channel>,
    pub state: AlertState,
    /// Why the server paused the alert (e.g. a Pine runtime error).
    pub error: Option<String>,
    /// UTC ms.
    pub expires_at: Option<i64>,
    pub trigger_count: i64,
    /// UTC ms.
    pub last_triggered_at: Option<i64>,
    /// Pine library versions the script imports (`owner/Name/version`,
    /// the libraries they import included), resolved when the condition was
    /// saved. The alert keeps their sources, so it keeps working when a
    /// library is unpublished.
    pub libraries: Vec<String>,
    /// UTC ms.
    pub created_at: i64,
    /// UTC ms.
    pub updated_at: i64,
}

/// One entry of the trigger log.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TriggerView {
    pub id: i64,
    pub alert_id: Uuid,
    /// When the alert fired (UTC ms).
    pub fired_at: i64,
    /// Open time of the bar it fired on (UTC ms).
    pub bar_time: i64,
    /// The bar's close when it fired.
    pub price: f64,
    pub message: String,
    /// The delivery report (as from `POST /notifications/test`); `null` while
    /// sending or when the alert has no channels.
    #[schema(value_type = Option<crate::push::Report>)]
    pub delivery: Option<Value>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn conditions_roundtrip() {
        let c: AlertCondition =
            serde_json::from_value(json!({"type": "moving_up", "percent": 2.5, "bars": 10}))
                .unwrap();
        assert_eq!(
            c,
            AlertCondition::MovingUp {
                percent: 2.5,
                bars: 10
            }
        );
        let p: AlertCondition = serde_json::from_value(json!({
            "type": "pine", "source": "x", "trigger": {"type": "alert_condition", "id": 1}
        }))
        .unwrap();
        assert!(p.is_pine());
        assert!(
            serde_json::from_value::<AlertCondition>(
                json!({"type": "crossing", "value": 1, "x": 2})
            )
            .is_err()
        );
    }

    #[test]
    fn validates_price_conditions() {
        let bad = [
            AlertCondition::Crossing { value: f64::NAN },
            AlertCondition::EnteringChannel {
                lower: 2.0,
                upper: 1.0,
            },
            AlertCondition::MovingDown {
                percent: 0.0,
                bars: 3,
            },
            AlertCondition::MovingUp {
                percent: 1.0,
                bars: 0,
            },
        ];
        for c in bad {
            assert!(validate_condition(&c, &BTreeMap::new()).is_err(), "{c:?}");
        }
        assert!(
            validate_condition(&AlertCondition::LessThan { value: 3.0 }, &BTreeMap::new())
                .unwrap()
                .is_none()
        );
    }

    const SCRIPT: &str = "//@version=6\nindicator(\"x\")\nlen = input.int(3)\nalertcondition(close > ta.sma(close, len), \"Above\", \"{{ticker}} above\")\nif close < 0\n    alert(\"neg\")\n";

    #[test]
    fn compiles_pine_alerts() {
        let ok = compile_pine(
            SCRIPT,
            &BTreeMap::from([("0".into(), json!(5))]),
            &PineTrigger::AlertCondition { id: 0 },
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(ok.inputs.get(&0), Some(&Lit::Int(5)));
        assert!(
            compile_pine(
                SCRIPT,
                &BTreeMap::new(),
                &PineTrigger::AnyAlertCall,
                &BTreeMap::new()
            )
            .is_ok()
        );

        let err = |src: &str, inputs: BTreeMap<String, Value>, t: PineTrigger| {
            compile_pine(src, &inputs, &t, &BTreeMap::new())
                .err()
                .unwrap()[0]
                .clone()
        };
        let e = err(
            SCRIPT,
            BTreeMap::new(),
            PineTrigger::AlertCondition { id: 3 },
        );
        assert_eq!(e.field, "condition.trigger.id");
        let e = err(
            SCRIPT,
            BTreeMap::from([("0".into(), json!("x"))]),
            PineTrigger::AnyAlertCall,
        );
        assert_eq!(e.field, "condition.inputs");
        let e = err(
            SCRIPT,
            BTreeMap::from([("7".into(), json!(1))]),
            PineTrigger::AnyAlertCall,
        );
        assert_eq!(e.field, "condition.inputs");
        let plain = "//@version=6\nindicator(\"x\")\nplot(close)\n";
        let e = err(plain, BTreeMap::new(), PineTrigger::AnyAlertCall);
        assert!(e.message.contains("no alertcondition"), "{}", e.message);
        let only_cond = "//@version=6\nindicator(\"x\")\nalertcondition(close > open)\n";
        let e = err(only_cond, BTreeMap::new(), PineTrigger::AnyAlertCall);
        assert_eq!(e.field, "condition.trigger");
        let broken = "//@version=6\nindicator(\"x\")\nplot(close +)\n";
        let e = err(broken, BTreeMap::new(), PineTrigger::AnyAlertCall);
        assert!(e.message.starts_with("3:"), "{}", e.message);
    }

    #[test]
    fn detects_alert_calls() {
        assert!(calls_alert("alert(\"x\")"));
        assert!(calls_alert("if c\n    alert(\"x\", alert.freq_all)"));
        assert!(!calls_alert("x = alert.freq_all\nmy.alert(1)"));
        assert!(!calls_alert("alertcondition(c)"));
    }

    #[test]
    fn names_roundtrip() {
        for f in [
            Frequency::Once,
            Frequency::OncePerBar,
            Frequency::OncePerBarClose,
            Frequency::OncePerMinute,
        ] {
            assert_eq!(Frequency::parse(f.as_str()), Some(f));
        }
        for s in [
            AlertState::Active,
            AlertState::Paused,
            AlertState::Triggered,
            AlertState::Expired,
        ] {
            assert_eq!(AlertState::parse(s.as_str()), Some(s));
        }
        for c in Channel::ALL {
            assert_eq!(parse_channel(channel_str(c)), Some(c));
        }
        assert_eq!(
            normalize_channels(&[Channel::Email, Channel::Ntfy, Channel::Email]),
            vec![Channel::Ntfy, Channel::Email]
        );
    }
}
