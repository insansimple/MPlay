//! Parser XMLTV berbasis streaming (`quick-xml`) hemat memori dengan konversi offset zona waktu
//! ke Unix epoch UTC serta kueri acara **Now / Next** dan jadwal harian.

use std::io::BufRead;

use quick_xml::{Reader, events::Event};

use super::{EpgProgram, StreamError};

#[derive(Debug, Default)]
pub struct EpgGuide {
    programs: Vec<EpgProgram>,
}

impl EpgGuide {
    #[must_use]
    pub fn programs(&self) -> &[EpgProgram] {
        &self.programs
    }

    #[must_use]
    pub fn from_programs(mut programs: Vec<EpgProgram>) -> Self {
        programs.sort_by_key(|p| (p.channel_tvg_id.clone(), p.start_ts));
        Self { programs }
    }

    /// Mengembalikan `(acara_sekarang, acara_berikutnya)` untuk `tvg_id` pada `now_ts` (Unix UTC).
    #[must_use]
    pub fn now_and_next(
        &self,
        tvg_id: &str,
        now_ts: i64,
    ) -> (Option<&EpgProgram>, Option<&EpgProgram>) {
        let mut current = None;
        let mut next = None;
        for prog in &self.programs {
            if prog.channel_tvg_id != tvg_id {
                continue;
            }
            if prog.start_ts <= now_ts && now_ts < prog.end_ts {
                current = Some(prog);
            } else if prog.start_ts > now_ts {
                next = Some(prog);
                break;
            }
        }
        (current, next)
    }

    /// Mengembalikan semua acara yang tumpang tindih dengan rentang `[day_start_ts, day_end_ts)`.
    #[must_use]
    pub fn schedule_in_range(
        &self,
        tvg_id: &str,
        range_start_ts: i64,
        range_end_ts: i64,
    ) -> Vec<&EpgProgram> {
        self.programs
            .iter()
            .filter(|p| {
                p.channel_tvg_id == tvg_id && p.end_ts > range_start_ts && p.start_ts < range_end_ts
            })
            .collect()
    }
}

#[derive(Default)]
struct ProgramBuilder {
    channel_tvg_id: String,
    start_ts: i64,
    end_ts: i64,
    title: String,
    description: Option<String>,
    in_title: bool,
    in_desc: bool,
}

pub fn parse_xmltv<R: BufRead>(reader_src: R) -> Result<EpgGuide, StreamError> {
    let mut reader = Reader::from_reader(reader_src);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut programs = Vec::new();
    let mut current: Option<ProgramBuilder> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => handle_start(&e, &mut current),
            Ok(Event::Text(t)) => {
                if let Some(pb) = current.as_mut() {
                    let s = t
                        .xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .into_owned();
                    if pb.in_title && pb.title.is_empty() {
                        pb.title = s;
                    } else if pb.in_desc && pb.description.is_none() {
                        pb.description = Some(s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                match name.as_ref() {
                    "title" => {
                        if let Some(pb) = current.as_mut() {
                            pb.in_title = false;
                        }
                    }
                    "desc" => {
                        if let Some(pb) = current.as_mut() {
                            pb.in_desc = false;
                        }
                    }
                    "programme" => {
                        if let Some(pb) = current.take()
                            && !pb.channel_tvg_id.is_empty()
                            && pb.end_ts > pb.start_ts
                            && !pb.title.is_empty()
                        {
                            programs.push(EpgProgram {
                                channel_tvg_id: pb.channel_tvg_id,
                                start_ts: pb.start_ts,
                                end_ts: pb.end_ts,
                                title: pb.title,
                                description: pb.description,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(StreamError::EpgParse(err.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(EpgGuide::from_programs(programs))
}

fn handle_start(e: &quick_xml::events::BytesStart<'_>, current: &mut Option<ProgramBuilder>) {
    let name = e.name();
    match name.as_ref() {
        "programme" => {
            let mut pb = ProgramBuilder::default();
            for attr in e.attributes().flatten() {
                let Ok(val) = attr.normalized_value(quick_xml::XmlVersion::Implicit1_0) else {
                    continue;
                };
                match attr.key.as_ref() {
                    "channel" => pb.channel_tvg_id = val.into_owned(),
                    "start" => {
                        if let Some(ts) = parse_xmltv_timestamp(&val) {
                            pb.start_ts = ts;
                        }
                    }
                    "stop" => {
                        if let Some(ts) = parse_xmltv_timestamp(&val) {
                            pb.end_ts = ts;
                        }
                    }
                    _ => {}
                }
            }
            *current = Some(pb);
        }
        "title" => {
            if let Some(pb) = current.as_mut() {
                pb.in_title = true;
            }
        }
        "desc" => {
            if let Some(pb) = current.as_mut() {
                pb.in_desc = true;
            }
        }
        _ => {}
    }
}

/// Mengonversi timestamp XMLTV `YYYYMMDDHHMMSS [±HHMM]` ke Unix epoch UTC detik.
#[must_use]
pub fn parse_xmltv_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 12 {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(4..6)?.parse().ok()?;
    let day: u32 = s.get(6..8)?.parse().ok()?;
    let hour: i64 = s.get(8..10)?.parse().ok()?;
    let min: i64 = s.get(10..12)?.parse().ok()?;
    let sec: i64 = if s.len() >= 14 && s.as_bytes()[12].is_ascii_digit() {
        s.get(12..14)?.parse().ok()?
    } else {
        0
    };

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=59).contains(&sec)
    {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let local_secs = days * 86_400 + hour * 3_600 + min * 60 + sec;

    let offset_secs = parse_tz_offset(s.get(14..).unwrap_or(""));
    Some(local_secs - offset_secs)
}

fn parse_tz_offset(tail: &str) -> i64 {
    let t = tail.trim();
    if t.len() < 5 {
        return 0;
    }
    let sign = match t.as_bytes()[0] {
        b'+' => 1_i64,
        b'-' => -1_i64,
        _ => return 0,
    };
    let hh: i64 = t.get(1..3).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mm: i64 = t.get(3..5).and_then(|v| v.parse().ok()).unwrap_or(0);
    sign * (hh * 3_600 + mm * 60)
}

/// Algoritma Howard Hinnant `days_from_civil` (hari sejak `1970-01-01`).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn converts_xmltv_timestamps_with_timezone_offsets() {
        let utc = parse_xmltv_timestamp("20260101000000 +0000").unwrap();
        let wib = parse_xmltv_timestamp("20260101070000 +0700").unwrap();
        let est = parse_xmltv_timestamp("20251231190000 -0500").unwrap();
        assert_eq!(utc, wib);
        assert_eq!(utc, est);
        assert!(parse_xmltv_timestamp("bad").is_none());
    }

    #[test]
    fn parses_xmltv_and_queries_now_next_at_boundaries() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="tvri.id"><display-name>TVRI</display-name></channel>
  <programme start="20260101070000 +0700" stop="20260101080000 +0700" channel="tvri.id">
    <title>Berita Pagi</title>
    <desc>Ringkasan berita</desc>
  </programme>
  <programme start="20260101080000 +0700" stop="20260101090000 +0700" channel="tvri.id">
    <title>Dialog Nusantara</title>
  </programme>
  <programme start="20260101080000 +0700" channel="broken.id">
    <title>Hilang Stop</title>
  </programme>
</tv>"#;
        let guide = parse_xmltv(Cursor::new(xml)).unwrap();
        assert_eq!(guide.programs().len(), 2);

        let t0700 = parse_xmltv_timestamp("20260101070000 +0700").unwrap();
        let t0800 = parse_xmltv_timestamp("20260101080000 +0700").unwrap();
        let (now, next) = guide.now_and_next("tvri.id", t0700);
        assert_eq!(now.unwrap().title, "Berita Pagi");
        assert_eq!(next.unwrap().title, "Dialog Nusantara");

        let (now2, next2) = guide.now_and_next("tvri.id", t0800);
        assert_eq!(now2.unwrap().title, "Dialog Nusantara");
        assert!(next2.is_none());

        assert_eq!(
            guide.schedule_in_range("tvri.id", t0700, t0800 + 60).len(),
            2
        );
    }
}
