// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Streaming reader and writer for both generations of laPower CSV. Parsing
//! completes into a private recording before the live view can be replaced.
use super::*;
use crate::app_error::AppError;
use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::{self, BufRead, Read, Write};

const MAX_LINE: u64 = 1 << 20;
const LEGACY: &str = "Time(D.hh:mm:ss.ms)";

pub fn clean_cell(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut units = 0;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | '"') {
            space = !out.is_empty();
            continue;
        }
        units += usize::from(space) + c.len_utf16();
        if units > limit {
            break;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(if out.is_empty() {
            match c {
                '=' => '＝',
                '+' => '＋',
                '-' => '－',
                '@' => '＠',
                other => other,
            }
        } else {
            c
        });
    }
    out
}

pub fn marker(text: &str) -> String {
    clean_cell(text, 40)
}

fn duration(s: f64, fixed: bool) -> String {
    let seconds = if fixed {
        s.clamp(0., 9999. * 86400.)
    } else {
        s.max(0.)
    };
    let days = (seconds / 86400.).floor() as u64;
    let rem = seconds - days as f64 * 86400.;
    let whole = rem as u64;
    let ms = (rem.fract() * 1000.) as u32;
    let prefix = if fixed {
        format!("{days:04}.")
    } else if days > 0 {
        format!("{days}.")
    } else {
        String::new()
    };
    format!(
        "{prefix}{:02}:{:02}:{:02}.{ms:03}",
        whole / 3600,
        whole / 60 % 60,
        whole % 60
    )
}

fn relative(text: &str) -> Option<f64> {
    let text = text.trim_matches(['=', '"']).trim();
    let mut items = text.split(':');
    let hours = items.next()?;
    let (days, hours) = hours.split_once('.').unwrap_or(("0", hours));
    let minutes = items.next()?.parse::<u64>().ok()?;
    let seconds = items.next()?.parse::<f64>().ok()?;
    if items.next().is_some() || seconds < 0. {
        return None;
    }
    Some(
        days.parse::<u64>().ok()? as f64 * 86400.
            + hours.parse::<u64>().ok()? as f64 * 3600.
            + minutes as f64 * 60.
            + seconds,
    )
}

// Original instrument files allowed a numeric prefix and an arbitrary unit.
// Modern exports use exact cells so a damaged value cannot turn into a zero.
fn legacy_value(text: &str) -> f64 {
    if let Ok(value) = text.parse() {
        return value;
    }
    let mut prefix = text
        .trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.')
        .trim_end();
    if let Some(end) = prefix.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E'))
    {
        prefix = &prefix[..end];
    }
    prefix.parse().unwrap_or(f64::NAN)
}

#[derive(Default)]
struct Clock {
    prefix: String,
    second: i64,
}

impl Clock {
    fn parse(&mut self, text: &str) -> Option<f64> {
        let text = text.trim().trim_matches(['=', '"']).trim();
        let (date, fraction) = text.split_once('.').unwrap_or((text, ""));
        if date.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if self.prefix != date {
            let date_time = NaiveDateTime::parse_from_str(
                &date.replace('/', "-").replace('T', " "),
                "%Y-%m-%d %H:%M:%S",
            )
            .ok()?;
            self.second = Local
                .from_local_datetime(&date_time)
                .earliest()?
                .timestamp();
            self.prefix.clear();
            self.prefix.push_str(date);
        }
        let mut factor = 100.;
        let mut ms = 0.;
        for digit in fraction.bytes().take(15) {
            ms += f64::from(digit - b'0') * factor;
            factor *= 0.1;
        }
        Some(self.second as f64 * 1000. + ms)
    }

    fn update_prefix(&mut self, second: i64) -> bool {
        if self.second != second || self.prefix.is_empty() {
            let Some(date) = chrono::DateTime::from_timestamp(second, 0) else {
                return false;
            };
            self.second = second;
            self.prefix.clear();
            let _ = std::fmt::Write::write_fmt(
                &mut self.prefix,
                format_args!("{}", date.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S")),
            );
        }
        true
    }

    fn write_to(&mut self, out: &mut impl Write, ms: f64, fraction: bool) -> io::Result<()> {
        if !ms.is_finite() {
            return Ok(());
        }
        let rounded = ms.round() as i64;
        let second = rounded.div_euclid(1000);
        if !self.update_prefix(second) {
            return Ok(());
        }
        out.write_all(self.prefix.as_bytes())?;
        if fraction {
            write!(out, ".{:03}", rounded.rem_euclid(1000))?;
        }
        Ok(())
    }

    fn format(&mut self, ms: f64, fraction: bool) -> String {
        let mut buf = Vec::with_capacity(24);
        let _ = self.write_to(&mut buf, ms, fraction);
        String::from_utf8(buf).unwrap_or_default()
    }
}

pub fn system_time(ms: f64) -> String {
    Clock::default().format(ms, true)
}

struct Header {
    precise: bool,
    expected: usize,
    signal: [usize; CHANNELS],
    x: usize,
    relative: usize,
    clock: usize,
    timestamp: usize,
    interval: usize,
    magnitude: usize,
    segment: usize,
    marker: usize,
}

impl Header {
    fn parse(text: &str) -> Self {
        let cells: Vec<_> = text.split(',').map(str::trim).collect();
        let index = |key| cells.iter().position(|v| *v == key).unwrap_or(usize::MAX);
        let clock = index("SystemTime");
        let timestamp = index("Timestamp(ms)");
        let relative = index("RelativeTime(s)");
        let software = index("SoftwareTime(s)");
        let precise = (clock != usize::MAX && software != usize::MAX)
            || (timestamp != usize::MAX && relative != usize::MAX);
        let columns = [
            "Voltage", "Current", "Power", "Temp", "D+", "D-", "CC1", "CC2",
        ];
        let signal = std::array::from_fn(|i| {
            cells
                .iter()
                .position(|v| v.starts_with(columns[i]) && !v.starts_with("CurrentMagnitude"))
                .unwrap_or(if i < 3 { i + 1 } else { usize::MAX })
        });
        Self {
            precise,
            signal,
            clock,
            timestamp,
            expected: if text.ends_with(',') { cells.len() } else { 0 },
            x: if software == usize::MAX {
                relative
            } else {
                software
            },
            relative: index(LEGACY),
            interval: index("SampleInterval(ms)"),
            segment: index("RecordingSegment"),
            marker: index("Marker"),
            magnitude: index("CurrentMagnitude(A)"),
        }
    }

    fn row(&self, fields: &[&str], signed: bool, clock: &mut Clock) -> Option<Point> {
        if self.signal[..3].iter().any(|&i| i >= fields.len()) {
            return None;
        }
        let cell = |i: usize| fields.get(i).copied().unwrap_or_default();
        let numeric = |i: usize| cell(i).parse::<f64>().unwrap_or(f64::NAN);
        let mut x = numeric(self.x);
        if !x.is_finite() {
            x = relative(cell(self.relative))?;
        }
        if !x.is_finite() {
            return None;
        }
        let mut values = self.signal.map(|i| {
            if self.precise {
                numeric(i)
            } else {
                legacy_value(cell(i))
            }
        });
        if !self.precise {
            if values[..3].iter().any(|v| v.is_nan()) {
                return None;
            }
            if !signed {
                values[1] = values[1].abs();
            }
            values[2] = values[2].abs();
            for v in &mut values[3..] {
                if !v.is_finite() {
                    *v = f64::NAN;
                }
            }
        }
        let wall_ms = if self.clock == usize::MAX {
            numeric(self.timestamp)
        } else {
            clock.parse(cell(self.clock)).unwrap_or(f64::NAN)
        };
        let interval = numeric(self.interval);
        let magnitude = numeric(self.magnitude);
        Some(Point {
            x,
            wall_ms,
            values,
            segment: numeric(self.segment),
            interval_ms: if interval > 0. && interval <= 60000. {
                interval
            } else {
                f64::NAN
            },
            magnitude: if magnitude.is_finite() && magnitude >= values[1].abs() {
                magnitude
            } else {
                f64::NAN
            },
        })
    }
}

fn estimate_interval(data: &Recording) -> f64 {
    let mut steps: Vec<_> = (1..data.len())
        .map(|i| (data.x(i) - data.x(i - 1)) * 1000.)
        .filter(|v| *v > 0. && v.is_finite())
        .take(200)
        .collect();
    if steps.is_empty() {
        return f64::NAN;
    }
    steps.sort_unstable_by(f64::total_cmp);
    steps[(steps.len() - 1) / 2].clamp(1., 60000.)
}

fn derive_start(data: &Recording) -> Option<f64> {
    if data.start_ms.is_finite() {
        return Some(data.start_ms);
    }
    for i in 0..data.len() {
        let p = data.at(i);
        if p.wall_ms.is_finite() {
            let derived = p.wall_ms - p.x * 1000.;
            if derived.is_finite() {
                return Some(derived);
            }
        }
    }
    None
}

fn normalize(
    mut data: Recording,
    ordered: bool,
    declared: Option<f64>,
    start: Option<f64>,
    fallback: f64,
) -> Recording {
    if !ordered {
        let mut indices: Vec<_> = (0..data.len()).collect();
        indices.sort_by(|a, b| data.x(*a).partial_cmp(&data.x(*b)).unwrap());
        let mut sorted = Recording::default();
        for i in indices {
            if let Some(label) = data.markers_mut().remove(&i) {
                let index = sorted.len();
                sorted.markers_mut().insert(index, label);
            }
            sorted.push(data.at(i));
        }
        sorted.source = data.source;
        data = sorted;
    }
    let start = start.or_else(|| derive_start(&data)).unwrap_or(fallback);
    let interval = declared.unwrap_or_else(|| estimate_interval(&data));
    let mut recalc = false;
    for page in Arc::make_mut(&mut data.blocks) {
        let block = Arc::make_mut(page);
        let (mut times, mut rates) = (Column::default(), Column::default());
        let mut missing_wall = false;
        let mut missing_rate = false;
        for i in 0..block.x.len() {
            let wall = block.wall.get(i);
            let rate = block.interval.get(i);
            if !wall.is_finite() {
                missing_wall = true;
            }
            if !rate.is_finite() {
                missing_rate = true;
            }
        }
        if missing_wall {
            for (i, x) in block.x.iter().enumerate() {
                let wall = block.wall.get(i);
                times.push(
                    i,
                    if wall.is_finite() {
                        wall
                    } else {
                        start + x * 1000.
                    },
                );
            }
            block.wall = times;
        }
        if missing_rate && interval.is_finite() {
            for i in 0..block.x.len() {
                let rate = block.interval.get(i);
                rates.push(i, if rate.is_finite() { rate } else { interval });
            }
            block.interval = rates;
            recalc |= step_limit(interval) > 2.;
        }
    }
    for chunk in Arc::make_mut(&mut data.tail) {
        let chunk = Arc::make_mut(chunk);
        for p in &mut chunk.points {
            if !p.wall_ms.is_finite() {
                p.wall_ms = start + p.x * 1000.;
            }
            if !p.interval_ms.is_finite() && interval.is_finite() {
                p.interval_ms = interval;
                recalc |= step_limit(interval) > 2.;
            }
        }
    }
    if recalc {
        data.summary.energy = Energy::default();
        let mut prev = data.at(0);
        for i in 1..data.len() {
            let p = data.at(i);
            data.summary.energy.add_point(prev.x, prev.segment, p);
            prev = p;
        }
    }
    data.nominal_ms = interval;
    data.start_ms = start;
    data
}

pub fn read(mut reader: impl BufRead, signed: bool) -> Result<Recording, AppError> {
    let mut data = Recording::default();
    let mut header = None;
    let mut line = Vec::with_capacity(512);
    let mut clock = Clock::default();
    let mut declared = None;
    let mut start = None;
    let mut ordered = true;
    let mut trailing_commas = true;
    let fallback = chrono::Utc::now().timestamp_millis() as f64;
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| AppError::new("csvImportFailed", e.to_string()))?;
        if n == 0 {
            break;
        }
        if n > MAX_LINE as usize {
            return Err(AppError::message("csvLineTooLong", []));
        }
        let text = std::str::from_utf8(&line)
            .map_err(|e| AppError::new("fileInvalidBytes", e.to_string()))?
            .trim_start_matches('\u{feff}')
            .trim();
        if text.is_empty() {
            continue;
        }
        let (key, raw) = text.split_once(',').unwrap_or((text, ""));
        match key {
            "DateTime" if start.is_none() => {
                start = clock.parse(raw.split(',').next().unwrap_or(""));
                continue;
            }
            "SampTime(ms)" if declared.is_none() => {
                declared = raw
                    .split(',')
                    .next()
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .filter(|n| (1.0..=60000.).contains(n));
                continue;
            }
            _ => {}
        }
        let Some(columns): Option<&Header> = header.as_ref() else {
            match key {
                "Software" => data.source.software = clean_cell(raw, 80),
                "Device" => {
                    data.source.devices = raw
                        .split(" / ")
                        .map(|s| clean_cell(s, 80))
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" / ")
                }
                "Points"
                    if raw.len() <= 32
                        && raw.starts_with(|c: char| c.is_ascii_alphabetic())
                        && raw
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) =>
                {
                    data.source.points = raw.into()
                }
                "SystemTime" | LEGACY | "RelativeTime(s)" | "SoftwareTime(s)" | "Timestamp(ms)" => {
                    header = Some(Header::parse(text))
                }
                _ if text.contains("SoftwareTime(s)") && text.contains("Voltage") => {
                    header = Some(Header::parse(text))
                }
                _ => {}
            }
            continue;
        };
        let cells: Vec<_> = text.split(',').map(str::trim).collect();
        if line.last() != Some(&b'\n')
            && columns.precise
            && trailing_commas
            && !data.is_empty()
            && (!text.ends_with(',') || cells.len() < columns.expected)
        {
            break;
        }
        let Some(p) = columns.row(&cells, signed, &mut clock) else {
            continue;
        };
        // The recording limit is checked at resume. A recovery file can
        // legitimately be larger than today's limit or include a pause tail.
        if let Some(label) = cells.get(columns.marker).filter(|s| !s.is_empty()) {
            let label = marker(label);
            if !label.is_empty() {
                let index = data.len();
                data.markers_mut().insert(index, label);
            }
        }
        trailing_commas &= text.ends_with(',');
        ordered &= data.is_empty() || p.x >= data.last_x();
        data.append(p);
    }
    if data.is_empty() {
        return Err(AppError::new(
            "csvImportFailed",
            if header.is_none() {
                "Invalid CSV format: Header not found"
            } else {
                "No valid data found in CSV"
            },
        ));
    }
    Ok(normalize(data, ordered, declared, start, fallback))
}

#[derive(Clone, Copy)]
pub struct Options {
    pub temperature: bool,
    pub source: bool,
    pub markers: bool,
    pub recovery: bool,
}

pub const RECOVERY: Options = Options {
    temperature: true,
    source: true,
    markers: true,
    recovery: true,
};

fn rate(data: &Recording) -> f64 {
    let first = if data.is_empty() {
        f64::NAN
    } else {
        data.at(0).interval_ms
    };
    if first.is_finite() {
        first
    } else if data.nominal_ms.is_finite() {
        data.nominal_ms
    } else {
        0.
    }
}

pub fn patch(data: &Recording) -> String {
    format!(
        "SUM,{:012}\nTotalTime,{}\nSampTime(ms),{:06}\n",
        data.len(),
        duration(data.last_x(), true),
        rate(data).round().clamp(0., 999999.) as usize
    )
}

pub fn header(out: &mut impl Write, data: &Recording, options: Options) -> io::Result<()> {
    if options.recovery {
        out.write_all(patch(data).as_bytes())?;
    } else {
        writeln!(
            out,
            "SUM,{}\nTotalTime,{}\nSampTime(ms),{}",
            data.len(),
            duration(data.last_x(), false),
            rate(data)
        )?;
    }
    writeln!(
        out,
        "DateTime,{}",
        Clock::default().format(data.start_ms, false)
    )?;
    if options.source {
        writeln!(out, "Software,laPower {}", env!("CARGO_PKG_VERSION"))?;
        if !data.source.devices.is_empty() {
            writeln!(out, "Device,{}", data.source.devices)?;
        }
        if !data.source.points.is_empty() {
            writeln!(out, "Points,{}", data.source.points)?;
        }
    }
    write!(
        out,
        "\nSystemTime,SoftwareTime(s),Voltage(V),Current(A),Power(W),"
    )?;
    if options.temperature {
        write!(out, "Temp(°C),")?;
    }
    write!(out, "D+(V),D-(V),CC1(V),CC2(V),")?;
    if options.recovery || data.has_segments {
        write!(out, "RecordingSegment,")?;
    }
    write!(out, "SampleInterval(ms),")?;
    if options.recovery || data.has_magnitude {
        write!(out, "CurrentMagnitude(A),")?;
    }
    if options.markers {
        write!(out, "Marker,")?;
    }
    writeln!(out)
}

fn numeric(out: &mut impl Write, value: f64) -> io::Result<()> {
    if value.is_finite() {
        write!(out, "{value}")?;
    } else if value.is_infinite() {
        out.write_all(if value < 0. {
            b"-Infinity"
        } else {
            b"Infinity"
        })?;
    }
    out.write_all(b",")
}

pub fn rows(
    out: &mut impl Write,
    data: &Recording,
    start: usize,
    options: Options,
) -> io::Result<()> {
    let mut clock = Clock::default();
    for i in start..data.len() {
        let p = data.at(i);
        clock.write_to(out, p.wall_ms, true)?;
        out.write_all(b",")?;
        numeric(out, p.x)?;
        for (channel, v) in p.values.iter().enumerate() {
            if channel != 3 || options.temperature {
                numeric(out, *v)?;
            }
        }
        if options.recovery || data.has_segments {
            numeric(out, p.segment)?;
        }
        numeric(out, p.interval_ms)?;
        if options.recovery || data.has_magnitude {
            numeric(out, p.magnitude)?;
        }
        if options.markers {
            if let Some(label) = data.markers.get(&i) {
                out.write_all(label.as_bytes())?;
            }
            out.write_all(b",")?;
        }
        out.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor};

    fn decode(bytes: &[u8], signed: bool) -> Recording {
        // Split headers, CRLF, multibyte labels and numbers across reads.
        read(BufReader::with_capacity(37, Cursor::new(bytes)), signed).unwrap()
    }

    #[test]
    fn legacy_units_missing_values_and_clock_survive_import() {
        let csv = concat!(
            "\u{feff}DateTime,2024/2/29 12:34:56.78925\r\n",
            "Time(D.hh:mm:ss.ms),Voltage(V),Current(A),Power(W),CC2(V),Temp(°C),D-(V),CC1(V),D+(V),\r\n",
            "=\"0.01:02:03.500\",5V,-2A,-10W,4,21,2,3,1,\r\n",
            "00:00:01,,2,10,\r\n",
            "1.00:00:00.250,Infinity,-Infinity,-Infinity,0,,NaN,Infinity,-Infinity,"
        );
        let data = decode(csv.as_bytes(), true);
        assert_eq!(data.len(), 2);
        assert_eq!(data.at(0).x, 3723.5);
        assert_eq!(data.at(1).x, 86400.25);
        assert_eq!(data.at(0).values, [5., -2., 10., 21., 1., 2., 3., 4.]);
        assert_eq!(data.at(0).wall_ms, data.start_ms + 3723500.);
        assert_eq!(data.start_ms.fract(), 0.25);
        assert_eq!(
            data.at(1).values[..3],
            [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY]
        );
        assert!(data.at(1).values[3..7].iter().all(|v| v.is_nan()));
        assert_eq!(decode(csv.as_bytes(), false).at(0).values[1], 2.);
        assert!(!data.has_segments);
    }

    #[test]
    fn out_of_order_rows_keep_labels_magnitudes_and_integration_boundaries() {
        let csv = concat!(
            "SampTime(ms),5000\nDevice,Unit A / Unit B\nPoints,mean\n",
            "Time(D.hh:mm:ss.ms),Voltage(V),Current(A),Power(W),RelativeTime(s),Timestamp(ms),RecordingSegment,SampleInterval(ms),CurrentMagnitude(A),Marker,\n",
            ",5,-1,10,5,5000,3,,2,=B,\n",
            ",5,-1,5,0,0,3,,1,A,\n",
            ",5,,15,5,5001,3,250,,C,\n",
            ",5,-1,12,10,10000,3,250,0.5,D,\n",
            ",5,-1,12,10.25,10250,4,250,,E,\n",
            ",5,-1,12,10.5,10500,4,250,3,F,\n",
            ",5,-1,12,11,11"
        );
        let data = decode(csv.as_bytes(), false);
        assert_eq!(data.len(), 6);
        assert_eq!(
            data.markers
                .values()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["A", "＝B", "C", "D", "E", "F"]
        );
        assert_eq!(data.source.devices, "Unit A / Unit B");
        assert_eq!(data.source.points, "mean");
        assert_eq!(data.at(1).interval_ms, 5000.);
        assert_eq!(data.at(2).interval_ms, 250.);
        assert_eq!(data.at(1).values[1], -1.);
        assert_eq!(data.at(1).amps(), 2.);
        assert!(data.at(2).values[1].is_nan());
        assert!(data.at(3).magnitude.is_nan());
        assert_eq!(data.at(2).wall_ms, 5001.);
        // The 5 s step is valid only at the first rate. Crossing the pause
        // adds nothing. The final step uses the mean absolute current.
        assert!((data.summary.energy.wh - 53. / 3600.).abs() < 1e-14);
        assert!((data.summary.energy.mah - 10750. / 3600.).abs() < 1e-12);
        assert_eq!(data.stats(1..5).energy, Energy::default());
        assert_eq!(data.window(5., 5.), 1..3);
        assert_eq!(data.nearest(5.), Some(2));
        assert!((data.stats(1..6).energy.mah - 750. / 3600.).abs() < 1e-12);
    }

    #[test]
    fn recovery_prefix_and_immutable_pages_round_trip_across_resume() {
        let mut data = Recording::default();
        let sample = |i: usize| Point {
            x: i as f64 / 1000.,
            wall_ms: 1_700_000_000_000. + i as f64,
            values: [
                f64::from_bits(1),
                -(i as f64),
                i as f64,
                f64::NAN,
                -0.,
                f64::INFINITY,
                -1e200,
                0.,
            ],
            interval_ms: 1.,
            segment: if i <= PAGE { 1. } else { 2. },
            magnitude: f64::NAN,
        };
        for i in 0..PAGE - 1 {
            data.push(sample(i));
        }
        data.markers_mut().insert(PAGE - 2, "记录一".into());
        let snapshot = data.clone();
        let mut bytes = Vec::new();
        header(&mut bytes, &snapshot, RECOVERY).unwrap();
        rows(&mut bytes, &snapshot, 0, RECOVERY).unwrap();
        for i in PAGE - 1..PAGE + 3 {
            data.push(sample(i));
        }
        data.markers_mut().insert(PAGE + 1, "记录二".into());
        rows(&mut bytes, &data, snapshot.len(), RECOVERY).unwrap();
        let new_header = patch(&data);
        assert_eq!(patch(&snapshot).len(), new_header.len());
        bytes[..new_header.len()].copy_from_slice(new_header.as_bytes());
        assert_eq!(snapshot.len(), PAGE - 1);
        assert_eq!(snapshot.markers.len(), 1);
        let parsed = decode(&bytes, false);
        assert_eq!(parsed.len(), PAGE + 3);
        assert_eq!(parsed.markers, data.markers);
        assert_eq!(parsed.summary.energy, data.summary.energy);
        for i in 0..parsed.len() {
            let expected = sample(i);
            let actual = parsed.at(i);
            assert_eq!(
                actual.values.map(f64::to_bits),
                expected.values.map(f64::to_bits)
            );
            assert_eq!(actual.x, expected.x);
            assert_eq!(actual.wall_ms, expected.wall_ms);
            assert_eq!(actual.segment, expected.segment);
        }
        let range = PAGE - 1..PAGE + 3;
        let summary = parsed.stats(range);
        assert_eq!(summary.signals[1].count, 4);
        assert_eq!(summary.signals[3].count, 0);
        let crossing = PAGE as f64 * (parsed.x(PAGE) - parsed.x(PAGE - 1));
        let last = (PAGE + 2) as f64 * (parsed.x(PAGE + 2) - parsed.x(PAGE + 1));
        assert!((summary.energy.wh - (crossing + last) / 3600.).abs() < 1e-14);
    }

    #[test]
    fn oversized_csv_row_and_invalid_utf8_reject_partial_dataset() {
        let mut rows =
            b"SystemTime,SoftwareTime(s),Voltage(V),Current(A),Power(W),\n,1,1,1,1,\n".to_vec();
        rows.push(255);
        assert_eq!(
            read(&rows[..], false).err().unwrap().code,
            "fileInvalidBytes"
        );
        rows.extend(std::iter::repeat_n(b'0', MAX_LINE as usize));
        assert_eq!(read(&rows[..], false).err().unwrap().code, "csvLineTooLong");
    }

    #[test]
    fn import_without_datetime_header_preserves_row_derived_start_ms() {
        let csv = concat!(
            "Timestamp(ms),RelativeTime(s),Voltage(V),Current(A),Power(W),\n",
            "1700000001000,1.0,5,1,5,\n",
            ",2.0,5,1,5,\n",
        );
        let data = decode(csv.as_bytes(), false);
        assert_eq!(data.start_ms, 1_700_000_000_000.);
        assert_eq!(data.at(0).wall_ms, 1_700_000_001_000.);
        assert_eq!(data.at(1).wall_ms, 1_700_000_002_000.);

        // When row 0 has no wall timestamp, fall back to a later finite row before Utc::now().
        let missing_first = concat!(
            "Timestamp(ms),RelativeTime(s),Voltage(V),Current(A),Power(W),\n",
            ",0.0,5,1,5,\n",
            "1700000005000,5.0,5,1,5,\n",
        );
        let data = decode(missing_first.as_bytes(), false);
        assert_eq!(data.start_ms, 1_700_000_000_000.);
        assert_eq!(data.at(0).wall_ms, 1_700_000_000_000.);
        assert_eq!(data.at(1).wall_ms, 1_700_000_005_000.);

        // Without header or row timestamps, start_ms falls back to a finite wall time.
        let no_clock = concat!(
            "RelativeTime(s),Voltage(V),Current(A),Power(W),\n",
            "0.0,5,1,5,\n",
        );
        let data = decode(no_clock.as_bytes(), false);
        assert!(data.start_ms.is_finite());
        assert_eq!(data.at(0).wall_ms, data.start_ms);
    }
}
