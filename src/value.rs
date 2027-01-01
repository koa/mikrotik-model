use crate::ascii::AsciiString;
use encoding_rs::mem::{decode_latin1, encode_latin1_lossy};
use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use log::{error, warn};
use mac_address::MacAddress;
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    fmt::{Debug, Display, Formatter, Write},
    hash::Hash,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ops::Range,
    str::FromStr,
    time::Duration,
};

pub enum ParseRosValueResult<V> {
    None,
    Value(V),
    Invalid,
}

impl<V> ParseRosValueResult<V> {
    pub fn map<R>(self, f: impl FnOnce(V) -> R) -> ParseRosValueResult<R> {
        match self {
            ParseRosValueResult::None => ParseRosValueResult::None,
            ParseRosValueResult::Value(v) => ParseRosValueResult::Value(f(v)),
            ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
        }
    }
}

impl<V> ParseRosValueResult<V> {
    pub fn ok(self) -> Option<V> {
        match self {
            ParseRosValueResult::None => None,
            ParseRosValueResult::Value(v) => Some(v),
            ParseRosValueResult::Invalid => None,
        }
    }
}

impl<V: Debug> Debug for ParseRosValueResult<V> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseRosValueResult::None => f.write_str("None"),
            ParseRosValueResult::Value(v) => {
                f.write_str("Value: ")?;
                v.fmt(f)
            }
            ParseRosValueResult::Invalid => f.write_str("Invalid"),
        }
    }
}
impl<V: PartialEq> PartialEq for ParseRosValueResult<V> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ParseRosValueResult::None, ParseRosValueResult::None) => true,
            (ParseRosValueResult::Value(lhs), ParseRosValueResult::Value(rhs)) => lhs == rhs,
            (ParseRosValueResult::Invalid, ParseRosValueResult::Invalid) => true,
            _ => false,
        }
    }
}
impl<V: Clone> Clone for ParseRosValueResult<V> {
    fn clone(&self) -> Self {
        match self {
            ParseRosValueResult::None => ParseRosValueResult::None,
            ParseRosValueResult::Value(v) => ParseRosValueResult::Value(v.clone()),
            ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
        }
    }
}
impl<V: Copy> Copy for ParseRosValueResult<V> {}

pub trait RosValue: Sized + Debug + 'static {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self>;
    fn encode_ros(&self) -> Cow<'_, [u8]>;
    /// The name it refers to in a field with `ref=X`/`ref=>X`: its value, unless the value
    /// is no name ([`IpOrInterface`]'s address).
    fn referenced(&self) -> Option<Cow<'_, [u8]>> {
        Some(self.encode_ros())
    }
}

impl RosValue for Box<[u8]> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        ParseRosValueResult::Value(value.into())
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        self.as_ref().into()
    }
}

impl RosValue for AsciiString {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        ParseRosValueResult::Value(AsciiString(Box::from(value)))
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(&self.0)
    }
}

macro_rules! parameter_value_impl {
        ($($t:ty)*) => {$(
            impl RosValue for $t {
                fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
                    if value.is_empty() {
                        ParseRosValueResult::None
                    } else if !value.is_ascii(){
                        ParseRosValueResult::Invalid
                    } else {
                        match <$t>::from_str(String::from_utf8_lossy(value).as_ref()) {
                            Ok(v) => ParseRosValueResult::Value(v),
                            Err(e) => {
                                error!("Cannot parse {}: {e}",String::from_utf8_lossy(value));
                                ParseRosValueResult::Invalid},
                        }
                    }
                }

                fn encode_ros(&self) -> Cow<'_, [u8]> {
                    Cow::Owned(self.to_string().as_bytes().into())
                }
            }
        )*}
    }
parameter_value_impl! { isize i8 i16 i32 i64 i128 usize u8 u16 u32 u64 u128 f32 f64}

impl RosValue for bool {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match value {
            b"" => ParseRosValueResult::None,
            b"true" | b"yes" => ParseRosValueResult::Value(true),
            b"false" | b"no" => ParseRosValueResult::Value(false),
            _ => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match *self {
            true => Cow::Borrowed(b"yes"),
            false => Cow::Borrowed(b"no"),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Hex<V: Copy + Eq + Hash>(pub V);

macro_rules! hex_value_impl {
        ($($t:ty)*) => {$(
            impl RosValue for  Hex<$t>  {
                fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
                    if value.is_empty() {
                        ParseRosValueResult::None
                    } else if !value.is_ascii(){
                        ParseRosValueResult::Invalid
                    } else {
                        match if let Some(hex_value) = value.strip_prefix(b"0x") {
                            <$t>::from_str_radix(String::from_utf8_lossy(hex_value).as_ref(), 16)
                        } else {
                            String::from_utf8_lossy(value).parse::<$t>()
                        } {
                            Ok(v) => ParseRosValueResult::Value(Hex(v)),
                            Err(_) => ParseRosValueResult::Invalid,
                        }
                    }
                }

                fn encode_ros(&self) -> Cow<'_, [u8]> {
                    Cow::Owned( Vec::from( format!("0x{:X}", self.0).as_bytes()))
                }
            }
            impl Debug for Hex<$t>{
                fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
                    write!(f, "0x{:X}", self.0)
                }
            }
        )*}
    }
hex_value_impl! { isize i8 i16 i32 i64 i128 usize u8 u16 u32 u64 u128}

impl RosValue for Duration {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        let mut ret = Duration::default();
        let mut chars = value.iter().peekable();
        let mut unit = None;
        let mut number = 0;
        loop {
            #[allow(clippy::while_let_on_iterator)]
            while let Some(c) = chars.next() {
                if c.is_ascii_digit() {
                    number = number * 10 + (c - b'0') as u64;
                } else {
                    unit = Some(c);
                    break;
                }
            }
            if number == 0 && unit.is_none() {
                return ParseRosValueResult::Value(ret);
            }
            let duration = match unit {
                // a number without unit is seconds, as RouterOS reads `:delay 5`
                None => {
                    return ParseRosValueResult::Value(ret + Duration::from_secs(number));
                }
                Some(b's') => Duration::from_secs(number),
                // `ms`, as in `on-fail-retry-time=100ms`
                Some(b'm') if chars.peek() == Some(&&b's') => {
                    chars.next();
                    Duration::from_millis(number)
                }
                Some(b'm') => Duration::from_secs(60 * number),
                Some(b'h') => Duration::from_secs(3600 * number),
                Some(b'd') => Duration::from_secs(24 * 3600 * number),
                Some(b'w') => Duration::from_secs(7 * 24 * 3600 * number),
                Some(&u) => {
                    warn!(
                        "Invalid time unit {} on {}",
                        decode_latin1(value),
                        u as char
                    );
                    return ParseRosValueResult::Invalid;
                }
            };
            number = 0;
            unit = None;
            ret += duration;
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        let (secs, millis) = (self.as_secs(), self.subsec_millis());
        Cow::Owned(Vec::from(
            match (secs, millis) {
                (_, 0) => format!("{secs}s"),
                (0, _) => format!("{millis}ms"),
                _ => format!("{secs}s{millis}ms"),
            }
            .as_bytes(),
        ))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ClockFrequency(pub u32);
impl RosValue for ClockFrequency {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if let Some(number) = value.strip_suffix(b"MHz") {
            match String::from_utf8_lossy(number).as_ref().parse::<u32>() {
                Ok(v) => ParseRosValueResult::Value(ClockFrequency(v)),
                Err(_) => ParseRosValueResult::Invalid,
            }
        } else {
            ParseRosValueResult::Invalid
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Owned(Vec::from(format!("{}MHz", self.0).as_bytes()))
    }
}

/// A time of day, to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct TimeOfDay {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// A moment in the device's local time, as `/log` gives an entry's and `/interface` a link's
/// last change (`last-link-down-time`): RouterOS 7 gives the
/// whole date (`2026-11-13 04:32:21`, CHR 7.24.5, lab-np2 7.23.8, lab-crs125 7.24.6). The shorter forms are
/// RouterOS 6's (from its manual, not seen on a device here): month and day (`nov/13
/// 04:32:21`), the year too for another year (`nov/13/2025 04:32:21`), the time alone today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum LogTime {
    /// the whole date: year, month (1 to 12), day
    At {
        year: u16,
        month: u8,
        day: u8,
        time: TimeOfDay,
    },
    /// a day of this year
    ThisYear { month: u8, day: u8, time: TimeOfDay },
    /// today
    Today(TimeOfDay),
}

const MONTHS: [&[u8]; 12] = [
    b"jan", b"feb", b"mar", b"apr", b"may", b"jun", b"jul", b"aug", b"sep", b"oct", b"nov", b"dec",
];

fn number<N: FromStr>(text: &[u8]) -> Option<N> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

fn time_of_day(text: &[u8]) -> Option<TimeOfDay> {
    let mut parts = text.split(|&b| b == b':');
    let time = TimeOfDay {
        hour: number(parts.next()?)?,
        minute: number(parts.next()?)?,
        second: number(parts.next()?)?,
    };
    (parts.next().is_none() && time.hour < 24 && time.minute < 60 && time.second < 61)
        .then_some(time)
}

/// The device's date (`/system/clock`): `2026-11-26` (lab-crs125, 7.24.6), RouterOS 6's
/// `nov/26/2026` (from its manual, not seen on a device here).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ClockDate {
    pub year: u16,
    /// 1 to 12
    pub month: u8,
    pub day: u8,
}

fn clock_date(value: &[u8]) -> Option<ClockDate> {
    if let [year, month, day] = value.split(|&b| b == b'-').collect::<Vec<_>>()[..] {
        return Some(ClockDate {
            year: number(year)?,
            month: number(month)?,
            day: number(day)?,
        });
    }
    let [name, day, year] = value.split(|&b| b == b'/').collect::<Vec<_>>()[..] else {
        return None;
    };
    let name = name.to_ascii_lowercase();
    Some(ClockDate {
        year: number(year)?,
        month: MONTHS.iter().position(|month| **month == *name)? as u8 + 1,
        day: number(day)?,
    })
}

impl RosValue for ClockDate {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match clock_date(value) {
            Some(date) => ParseRosValueResult::Value(date),
            None => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Owned(format!("{:04}-{:02}-{:02}", self.year, self.month, self.day).into_bytes())
    }
}

impl RosValue for TimeOfDay {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match time_of_day(value) {
            Some(time) => ParseRosValueResult::Value(time),
            None => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Owned(self.to_string().into_bytes())
    }
}

fn log_time(value: &[u8]) -> Option<LogTime> {
    let Some(space) = value.iter().position(|&b| b == b' ') else {
        return time_of_day(value).map(LogTime::Today);
    };
    let (date, time) = (&value[..space], time_of_day(&value[space + 1..])?);
    if let [year, month, day] = date.split(|&b| b == b'-').collect::<Vec<_>>()[..] {
        return Some(LogTime::At {
            year: number(year)?,
            month: number(month)?,
            day: number(day)?,
            time,
        });
    }
    let parts = date.split(|&b| b == b'/').collect::<Vec<_>>();
    let name = parts.first()?.to_ascii_lowercase();
    let month = MONTHS.iter().position(|month| **month == *name)? as u8 + 1;
    match parts[1..] {
        [day] => Some(LogTime::ThisYear {
            month,
            day: number(day)?,
            time,
        }),
        [day, year] => Some(LogTime::At {
            year: number(year)?,
            month,
            day: number(day)?,
            time,
        }),
        _ => None,
    }
}

impl RosValue for LogTime {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match log_time(value) {
            Some(time) => ParseRosValueResult::Value(time),
            None => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Owned(self.to_string().into_bytes())
    }
}

impl Display for TimeOfDay {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// As RouterOS writes it.
impl Display for LogTime {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let month = |month: u8| {
            String::from_utf8_lossy(MONTHS[usize::from(month.clamp(1, 12)) - 1]).into_owned()
        };
        match self {
            LogTime::At {
                year,
                month,
                day,
                time,
            } => write!(f, "{year:04}-{month:02}-{day:02} {time}"),
            LogTime::ThisYear {
                month: m,
                day,
                time,
            } => write!(f, "{}/{day:02} {time}", month(*m)),
            LogTime::Today(time) => write!(f, "{time}"),
        }
    }
}

impl RosValue for MacAddress {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match MacAddress::from_str(String::from_utf8_lossy(value).as_ref()) {
            Ok(v) => ParseRosValueResult::Value(v),
            Err(_) => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        self.to_string().into_bytes().into()
    }
}
impl<V: RosValue> RosValue for Option<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match V::parse_ros(value) {
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(Some(v)),
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            None => b"".into(),
            Some(v) => v.encode_ros(),
        }
    }
}
impl<V: RosValue + Hash + Eq> RosValue for HashSet<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        let mut result = HashSet::new();
        match parse_ros_multiple(value, |v| {
            result.insert(v);
        }) {
            Ok(_) => ParseRosValueResult::Value(result),
            Err(_) => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        encode_ros_multiple(self.iter())
    }
}
impl<V: RosValue + Ord + Eq> RosValue for BTreeSet<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        let mut result = BTreeSet::new();
        match parse_ros_multiple(value, |v| {
            result.insert(v);
        }) {
            Ok(_) => ParseRosValueResult::Value(result),
            Err(_) => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        encode_ros_multiple(self.iter())
    }
}

/// An element of a list whose order counts (`mu; ordered`). Not every `RosValue`: a
/// `Box<[u8]>` is a raw text value.
pub trait OrderedElement: RosValue {}
impl OrderedElement for IpAddr {}
impl OrderedElement for Ipv4Addr {}
impl OrderedElement for Ipv6Addr {}

/// A list whose order counts (`ordered`), e.g. DNS servers by priority.
impl<V: OrderedElement> RosValue for Box<[V]> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        let mut result = Vec::new();
        match parse_ros_multiple(value, |v| result.push(v)) {
            Ok(_) => ParseRosValueResult::Value(result.into_boxed_slice()),
            Err(_) => ParseRosValueResult::Invalid,
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        encode_ros_multiple(self.iter())
    }
}

fn parse_ros_multiple<V: RosValue>(value: &[u8], mut appender: impl FnMut(V)) -> Result<(), ()> {
    if !(value.is_empty()) {
        for value in value.split(|ch| *ch == b',').map(V::parse_ros) {
            match value {
                ParseRosValueResult::None => {}
                ParseRosValueResult::Value(v) => {
                    appender(v);
                }
                ParseRosValueResult::Invalid => return Err(()),
            }
        }
    }
    Ok(())
}

fn encode_ros_multiple<'a>(
    values: impl Iterator<Item = &'a (impl RosValue + 'a)>,
) -> Cow<'static, [u8]> {
    let mut ret = Vec::new();
    for value in values {
        if !ret.is_empty() {
            ret.push(b',');
        }
        ret.extend_from_slice(value.encode_ros().as_ref());
    }
    ret.into()
}
#[derive(Debug, Clone, PartialEq)]
pub enum Auto<V: RosValue> {
    Auto,
    Value(V),
}
impl<V: RosValue> RosValue for Auto<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value == b"auto" {
            ParseRosValueResult::Value(Auto::Auto)
        } else {
            match RosValue::parse_ros(value) {
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(Auto::Value(v)),
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            Auto::Auto => b"auto".into(),
            Auto::Value(v) => v.encode_ros(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, PartialOrd, Hash, Eq, Ord)]
pub enum PossibleRangeDash<V: RosValue> {
    Range { start: V, end: V },
    Single(V),
}
impl<V: RosValue> From<Range<V>> for PossibleRangeDash<V> {
    fn from(value: Range<V>) -> Self {
        PossibleRangeDash::Range {
            start: value.start,
            end: value.end,
        }
    }
}
#[derive(Debug, Clone, PartialEq, PartialOrd, Hash, Eq, Ord)]
pub enum PossibleRangeDot<V: RosValue> {
    Range { start: V, end: V },
    Single(V),
}
impl<V: RosValue> From<Range<V>> for PossibleRangeDot<V> {
    fn from(value: Range<V>) -> Self {
        PossibleRangeDot::Range {
            start: value.start,
            end: value.end,
        }
    }
}
impl<V: RosValue + Clone + PartialEq> RosValue for PossibleRangeDash<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        let mut parts = value.splitn(2, |ch| *ch == b'-');
        if let Some(first_part) = parts.next() {
            if let Some(second_part) = parts.next() {
                match (V::parse_ros(first_part), V::parse_ros(second_part)) {
                    (ParseRosValueResult::Value(start), ParseRosValueResult::Value(end)) => {
                        ParseRosValueResult::Value(PossibleRangeDash::Range { start, end })
                    }
                    (ParseRosValueResult::Invalid, _) | (_, ParseRosValueResult::Invalid) => {
                        ParseRosValueResult::Invalid
                    }
                    _ => ParseRosValueResult::None,
                }
            } else {
                let both_values = V::parse_ros(first_part);
                both_values.map(|v| PossibleRangeDash::Single(v))
            }
        } else {
            ParseRosValueResult::None
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            PossibleRangeDash::Range { start, end } => {
                [start.encode_ros().as_ref(), b"-", end.encode_ros().as_ref()]
                    .concat()
                    .into()
            }
            PossibleRangeDash::Single(value) => value.encode_ros(),
        }
    }
}
impl<V: RosValue + Clone + PartialEq> RosValue for PossibleRangeDot<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if let Some((pos, _)) = value
            .windows(2)
            .enumerate()
            .find(|(_, chunk)| *chunk == b"..")
        {
            let first_part = &value[0..pos];
            let second_part = &value[pos + 2..];
            match (V::parse_ros(first_part), V::parse_ros(second_part)) {
                (ParseRosValueResult::Value(start), ParseRosValueResult::Value(end)) => {
                    ParseRosValueResult::Value(PossibleRangeDot::Range { start, end })
                }
                (ParseRosValueResult::Invalid, _) | (_, ParseRosValueResult::Invalid) => {
                    ParseRosValueResult::Invalid
                }
                _ => ParseRosValueResult::None,
            }
        } else {
            V::parse_ros(value).map(|v| PossibleRangeDot::Single(v))
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            PossibleRangeDot::Range { start, end } => [
                start.encode_ros().as_ref(),
                b"..",
                end.encode_ros().as_ref(),
            ]
            .concat()
            .into(),
            PossibleRangeDot::Single(value) => value.encode_ros(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RxTxPair<V: RosValue> {
    pub rx: V,
    pub tx: V,
}
impl<V: RosValue> RosValue for RxTxPair<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            let mut values = value.splitn(2, |ch| *ch == b'/').map(V::parse_ros);
            let rx = values.next();
            let tx = values.next();
            match (rx, tx) {
                (Some(ParseRosValueResult::Value(rx)), Some(ParseRosValueResult::Value(tx))) => {
                    ParseRosValueResult::Value(RxTxPair { rx, tx })
                }
                (None, _)
                | (_, None)
                | (Some(ParseRosValueResult::Invalid), _)
                | (_, Some(ParseRosValueResult::Invalid)) => ParseRosValueResult::Invalid,
                _ => ParseRosValueResult::None,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        [
            self.rx.encode_ros().as_ref(),
            b"/",
            self.tx.encode_ros().as_ref(),
        ]
        .concat()
        .into()
    }
}
impl<V: Default + RosValue> Default for RxTxPair<V> {
    fn default() -> Self {
        Self {
            rx: V::default(),
            tx: V::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatsPair<V: RosValue> {
    pub rx: V,
    pub tx: V,
}
impl<V: RosValue> RosValue for StatsPair<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            let mut values = value.splitn(2, |ch| *ch == b',').map(V::parse_ros);
            let rx = values.next();
            let tx = values.next();
            match (rx, tx) {
                (Some(ParseRosValueResult::Value(rx)), Some(ParseRosValueResult::Value(tx))) => {
                    ParseRosValueResult::Value(StatsPair { rx, tx })
                }
                (None, _)
                | (_, None)
                | (Some(ParseRosValueResult::Invalid), _)
                | (_, Some(ParseRosValueResult::Invalid)) => ParseRosValueResult::Invalid,
                _ => ParseRosValueResult::None,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        [
            self.rx.encode_ros().as_ref(),
            b",",
            self.tx.encode_ros().as_ref(),
        ]
        .concat()
        .into()
    }
}
impl<V: Default + RosValue> Default for StatsPair<V> {
    fn default() -> Self {
        Self {
            rx: V::default(),
            tx: V::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Ord, Eq, PartialOrd, Hash)]
pub enum HasNone<V: RosValue> {
    NoneValue,
    Value(V),
}

impl<V: RosValue> HasNone<V> {
    pub fn value(&self) -> Option<&V> {
        match self {
            HasNone::NoneValue => None,
            HasNone::Value(v) => Some(v),
        }
    }
}

impl<V: RosValue> RosValue for HasNone<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value == b"none" {
            ParseRosValueResult::Value(HasNone::NoneValue)
        } else {
            match RosValue::parse_ros(value) {
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(HasNone::Value(v)),
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            HasNone::NoneValue => b"none".into(),
            HasNone::Value(v) => v.encode_ros(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Default)]
pub enum HasUnlimited<V: RosValue> {
    #[default]
    Unlimited,
    Value(V),
}
impl<V: RosValue> RosValue for HasUnlimited<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value == b"unlimited" {
            ParseRosValueResult::Value(HasUnlimited::Unlimited)
        } else {
            match RosValue::parse_ros(value) {
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(HasUnlimited::Value(v)),
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            HasUnlimited::Unlimited => b"unlimited".into(),
            HasUnlimited::Value(v) => v.encode_ros(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Ord, Eq, Hash, PartialOrd)]
pub enum HasDisabled<V: RosValue> {
    Disabled,
    Value(V),
}
impl<V: RosValue> RosValue for HasDisabled<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value == b"disabled" {
            ParseRosValueResult::Value(HasDisabled::Disabled)
        } else {
            match RosValue::parse_ros(value) {
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(HasDisabled::Value(v)),
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            HasDisabled::Disabled => b"disabled".into(),
            HasDisabled::Value(v) => v.encode_ros(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Ord, Eq, Hash, PartialOrd)]
pub enum HasNever<V: RosValue> {
    Never,
    Value(V),
}
impl<V: RosValue> RosValue for HasNever<V> {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value == b"never" {
            ParseRosValueResult::Value(HasNever::Never)
        } else {
            match RosValue::parse_ros(value) {
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(HasNever::Value(v)),
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Invalid => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            HasNever::Never => b"never".into(),
            HasNever::Value(v) => v.encode_ros(),
        }
    }
}

impl RosValue for IpAddr {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match decode_latin1(value).parse::<IpAddr>() {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&self.to_string())).into()
    }
}
impl RosValue for Ipv4Addr {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match decode_latin1(value).parse::<Ipv4Addr>() {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&self.to_string())).into()
    }
}
impl RosValue for Ipv6Addr {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match decode_latin1(value).parse::<Ipv6Addr>() {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&self.to_string())).into()
    }
}

impl RosValue for IpNet {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            let string_value = decode_latin1(value);
            match IpNet::from_str(string_value.as_ref()) {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => match IpAddr::from_str(string_value.as_ref()) {
                    Ok(IpAddr::V4(addr_v4)) => {
                        ParseRosValueResult::Value(IpNet::V4(Ipv4Net::new(addr_v4, 32).unwrap()))
                    }
                    Ok(IpAddr::V6(addr_v6)) => {
                        ParseRosValueResult::Value(IpNet::V6(Ipv6Net::new(addr_v6, 128).unwrap()))
                    }
                    Err(_) => ParseRosValueResult::Invalid,
                },
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&format!("{}", self))).into()
    }
}
impl RosValue for Ipv4Net {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match Ipv4Net::from_str(decode_latin1(value).as_ref()) {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&format!("{}", self))).into()
    }
}
impl RosValue for Ipv6Net {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.is_empty() {
            ParseRosValueResult::None
        } else {
            match Ipv6Net::from_str(decode_latin1(value).as_ref()) {
                Ok(v) => ParseRosValueResult::Value(v),
                Err(_) => ParseRosValueResult::Invalid,
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Vec::from(encode_latin1_lossy(&format!("{}", self))).into()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct Id(pub u32);
impl RosValue for Id {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if let Some(number) = value.strip_prefix(b"*") {
            match u32::from_str_radix(decode_latin1(number).as_ref(), 16) {
                Ok(n) => ParseRosValueResult::Value(Id(n)),
                Err(_) => ParseRosValueResult::Invalid,
            }
        } else {
            ParseRosValueResult::Invalid
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        Cow::Owned(Vec::from(format!("*{:X}", self.0).as_bytes()))
    }
}

#[derive(Debug, Eq, PartialEq, Clone)]
pub struct IpWithInterface {
    pub ip: IpAddr,
    pub interface: Box<[u8]>,
}
impl RosValue for IpWithInterface {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if let Some((ip, if_name)) = split_once(value, b'%') {
            IpAddr::parse_ros(ip).map(|ip| IpWithInterface {
                ip,
                interface: if_name.into(),
            })
        } else {
            ParseRosValueResult::Invalid
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        [
            self.ip.encode_ros().as_ref(),
            b"%",
            self.interface.encode_ros().as_ref(),
        ]
        .concat()
        .into()
    }
}

fn split_once(value: &[u8], char: u8) -> Option<(&[u8], &[u8])> {
    let mut parts = value.splitn(2, |&ch| ch == char);
    let first_part = parts.next();
    let second_part = parts.next();
    Option::zip(first_part, second_part)
}

/// The `address-pool` of a DHCP server: a pool by name, or `static-only`, a server handing out
/// its static leases only (a network whose every address is taken has no pool).
#[derive(Debug, Eq, PartialEq, Clone)]
pub enum DhcpAddressPool {
    StaticOnly,
    Pool(AsciiString),
}

impl From<AsciiString> for DhcpAddressPool {
    fn from(name: AsciiString) -> Self {
        DhcpAddressPool::Pool(name)
    }
}

impl RosValue for DhcpAddressPool {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        match value {
            b"static-only" => ParseRosValueResult::Value(DhcpAddressPool::StaticOnly),
            name => AsciiString::parse_ros(name).map(DhcpAddressPool::Pool),
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            DhcpAddressPool::StaticOnly => Cow::Borrowed(b"static-only"),
            DhcpAddressPool::Pool(name) => name.encode_ros(),
        }
    }

    /// `static-only` refers to no pool.
    fn referenced(&self) -> Option<Cow<'_, [u8]>> {
        match self {
            DhcpAddressPool::StaticOnly => None,
            DhcpAddressPool::Pool(name) => Some(name.encode_ros()),
        }
    }
}

#[derive(Debug, Eq, PartialEq, Clone)]
pub enum IpOrInterface {
    Ip(IpAddr),
    Interface(Box<[u8]>),
    IpWithInterface(IpWithInterface),
}

impl From<IpAddr> for IpOrInterface {
    fn from(ip: IpAddr) -> Self {
        IpOrInterface::Ip(ip)
    }
}

impl From<IpWithInterface> for IpOrInterface {
    fn from(ip: IpWithInterface) -> Self {
        IpOrInterface::IpWithInterface(ip)
    }
}

impl RosValue for IpOrInterface {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if value.contains(&b'%') {
            IpWithInterface::parse_ros(value).map(IpOrInterface::IpWithInterface)
        } else {
            match IpAddr::parse_ros(value).map(IpOrInterface::Ip) {
                ParseRosValueResult::None => ParseRosValueResult::None,
                ParseRosValueResult::Value(v) => ParseRosValueResult::Value(v),
                ParseRosValueResult::Invalid => Box::parse_ros(value).map(IpOrInterface::Interface),
            }
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            IpOrInterface::Ip(ip) => ip.encode_ros(),
            IpOrInterface::Interface(ifname) => ifname.encode_ros(),
            IpOrInterface::IpWithInterface(ip_net) => ip_net.encode_ros(),
        }
    }

    /// An address refers to no interface, `fe80::1%ether1` to `ether1`.
    fn referenced(&self) -> Option<Cow<'_, [u8]>> {
        match self {
            IpOrInterface::Ip(_) => None,
            IpOrInterface::Interface(ifname) => Some(ifname.encode_ros()),
            IpOrInterface::IpWithInterface(ip) => Some(Cow::Borrowed(&ip.interface)),
        }
    }
}
/// One entry of a certificate's `subject-alt-name` as RouterOS prints it (`IP:127.0.0.1`,
/// `DNS:chr`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubjectAltName {
    Ip(IpAddr),
    Dns(AsciiString),
}

impl RosValue for SubjectAltName {
    fn parse_ros(value: &[u8]) -> ParseRosValueResult<Self> {
        if let Some(ip) = value.strip_prefix(b"IP:") {
            IpAddr::parse_ros(ip).map(SubjectAltName::Ip)
        } else if let Some(dns) = value.strip_prefix(b"DNS:") {
            AsciiString::parse_ros(dns).map(SubjectAltName::Dns)
        } else {
            ParseRosValueResult::Invalid
        }
    }

    fn encode_ros(&self) -> Cow<'_, [u8]> {
        match self {
            SubjectAltName::Ip(ip) => [b"IP:", ip.encode_ros().as_ref()].concat().into(),
            SubjectAltName::Dns(dns) => [b"DNS:", dns.0.as_ref()].concat().into(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct KeyValuePair<'a> {
    pub key: &'static [u8],
    pub value: Cow<'a, [u8]>,
}

impl KeyValuePair<'_> {
    pub fn into_owned(self) -> KeyValuePair<'static> {
        KeyValuePair {
            key: self.key,
            value: Cow::Owned(self.value.into_owned()),
        }
    }
}

impl Debug for KeyValuePair<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?}={:?}",
            decode_latin1(self.key),
            decode_latin1(self.value.as_ref())
        )
    }
}

pub fn write_script_string(target: &mut impl Write, value: &[u8]) -> core::fmt::Result {
    target.write_char('"')?;
    for character in value.iter().copied() {
        match character {
            b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
            | b' '
            | b'.'
            | b'-'
            | b','
            | b'/'
            | b':'
            | b'*' => target.write_char(character as char)?,
            b'"' | b'\\' => {
                target.write_char('\\')?;
                target.write_char(character as char)?;
            }
            b'\n' => target.write_str("\\n")?,
            b'\r' => target.write_str("\\r")?,
            b'\t' => target.write_str("\\t")?,
            b'\x07' => target.write_str("\\a")?,
            b'\x08' => target.write_str("\\b")?,
            ch => {
                target.write_char('\\')?;
                write!(target, "{:X}", ch)?;
            }
        }
    }
    target.write_char('"')?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_option_parse() {
        let x: ParseRosValueResult<Option<Box<[u8]>>> = RosValue::parse_ros(b"");
        println!("x: {x:?}");
    }
    #[test]
    fn test_hex_parse() {
        let parsed: ParseRosValueResult<Hex<u16>> = RosValue::parse_ros(b"0x8000");
        assert_eq!(parsed, ParseRosValueResult::Value(Hex(0x8000)));
        let encoded = Hex(0x8000).encode_ros();
        assert_eq!(encoded.as_ref(), b"0x8000");
    }
    #[test]
    fn test_duration() {
        for (text, duration) in [
            (b"100ms".as_slice(), Duration::from_millis(100)),
            (b"5m", Duration::from_secs(300)),
            (b"1h2m3s", Duration::from_secs(3723)),
            (b"1s500ms", Duration::from_millis(1500)),
            (b"0s", Duration::ZERO),
            // uptimes (`/system/resource`)
            (
                b"4d13h54m28s",
                Duration::from_secs(((4 * 24 + 13) * 60 + 54) * 60 + 28),
            ),
            (b"1w2d", Duration::from_secs(9 * 86400)),
        ] {
            assert_eq!(
                Duration::parse_ros(text),
                ParseRosValueResult::Value(duration)
            );
            assert_eq!(
                Duration::parse_ros(&duration.encode_ros()),
                ParseRosValueResult::Value(duration)
            );
        }
        assert_eq!(Duration::from_millis(100).encode_ros().as_ref(), b"100ms");
        // seconds without unit, also after other units
        assert_eq!(
            Duration::parse_ros(b"12"),
            ParseRosValueResult::Value(Duration::from_secs(12))
        );
        assert_eq!(
            Duration::parse_ros(b"1m30"),
            ParseRosValueResult::Value(Duration::from_secs(90))
        );
    }
    #[test]
    fn test_parse_id() {
        let parsed: ParseRosValueResult<Id> = RosValue::parse_ros(b"*4");
        assert_eq!(parsed, ParseRosValueResult::Value(Id(4)));
        let encoded = Id(4).encode_ros();
        assert_eq!(encoded.as_ref(), b"*4");
    }
    #[test]
    fn test_parse_id_hex() {
        let parsed: ParseRosValueResult<Id> = RosValue::parse_ros(b"*A");
        assert_eq!(parsed, ParseRosValueResult::Value(Id(10)));
        let encoded = Id(10).encode_ros();
        assert_eq!(encoded.as_ref(), b"*A");
    }
    #[test]
    fn test_address_ranges() {
        let parsed: ParseRosValueResult<BTreeSet<PossibleRangeDash<IpAddr>>> =
            RosValue::parse_ros(b"172.16.1.1-172.16.1.3,172.16.2.1,::1-::2");
        assert_eq!(
            parsed,
            ParseRosValueResult::Value(
                [
                    PossibleRangeDash::Range {
                        start: IpAddr::from_str("172.16.1.1").unwrap(),
                        end: IpAddr::from_str("172.16.1.3").unwrap()
                    },
                    PossibleRangeDash::Single(IpAddr::from_str("172.16.2.1").unwrap()),
                    PossibleRangeDash::Range {
                        start: IpAddr::from_str("::1").unwrap(),
                        end: IpAddr::from_str("::2").unwrap()
                    }
                ]
                .into_iter()
                .collect()
            )
        );
        if let ParseRosValueResult::Value(parsed) = parsed {
            let encoded = parsed.encode_ros();
            assert_eq!(
                encoded.as_ref(),
                b"172.16.1.1-172.16.1.3,::1-::2,172.16.2.1"
            );
        }
    }
    #[test]
    fn test_error_str() {
        let parsed: ParseRosValueResult<BTreeSet<PossibleRangeDash<IpAddr>>> =
            RosValue::parse_ros(b"172.16.1.1-172.16.1.3,172.16.2.1-172.16.2.1,::1-::2");
        println!("parsed: {:?}", parsed);
    }
    /// `/interface/wifi/configuration` reports `channel.reselect-interval` as a range (ap-aussen).
    #[test]
    fn a_range_of_durations_with_dots_parses() {
        use std::time::Duration;
        let parsed: ParseRosValueResult<PossibleRangeDot<Duration>> =
            RosValue::parse_ros(b"1h..5h");
        let ParseRosValueResult::Value(range) = parsed else {
            panic!("not parsed");
        };
        assert_eq!(
            range,
            PossibleRangeDot::Range {
                start: Duration::from_secs(3600),
                end: Duration::from_secs(5 * 3600),
            }
        );
    }
}
