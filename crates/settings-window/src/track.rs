//! Where the record's lines lie in time: the player's timeline and the line heard at a moment.

use crate::RecordLine;

/// A stretch of one voice: `who` is its `RecordLine::color`.
pub struct Part {
    pub start: f32,
    pub end: f32,
    pub who: i32,
}

/// The timeline is cut into this many cells, so a long record draws as quickly as a short one.
const CELLS: usize = 600;

/// Who speaks when: in each cell the one who speaks longest, equal neighbours joined.
pub fn parts(lines: &[RecordLine], duration: f32) -> Vec<Part> {
    if !duration.is_finite() || duration <= 0.0 {
        return vec![];
    }
    let cell = duration / CELLS as f32;
    let mut heard: Vec<Vec<(i32, f32)>> = vec![vec![]; CELLS];
    for l in lines.iter().filter(|l| l.start >= 0.0 && l.end > l.start) {
        let (first, last) = ((l.start / cell) as usize, (l.end / cell).ceil() as usize);
        for (i, voices) in heard.iter_mut().enumerate().take(last).skip(first) {
            let time = l.end.min((i + 1) as f32 * cell) - l.start.max(i as f32 * cell);
            match voices.iter_mut().find(|(c, _)| *c == l.color) {
                Some((_, t)) => *t += time,
                None => voices.push((l.color, time)),
            }
        }
    }
    let mut out: Vec<Part> = vec![];
    let mut before = None;
    for (i, voices) in heard.iter().enumerate() {
        let now = voices.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|v| v.0);
        let end = (i + 1) as f32 * cell;
        match (now, out.last_mut()) {
            (Some(_), Some(p)) if now == before => p.end = end,
            (Some(who), _) => out.push(Part { start: i as f32 * cell, end, who }),
            _ => {}
        }
        before = now;
    }
    out
}

/// The line heard at `at`; between lines the one that began last; -1 before the first.
pub fn line_at(lines: impl Iterator<Item = RecordLine>, at: f32) -> i32 {
    let (mut heard, mut began) = (-1, -1);
    for (i, l) in lines.enumerate().filter(|(_, l)| l.start >= 0.0 && l.start <= at) {
        began = i as i32;
        if at < l.end {
            heard = began;
        }
    }
    if heard >= 0 { heard } else { began }
}

/// Where the next (`by` > 0) or the previous line begins; a line just begun counts as the one to leave.
pub fn step(lines: impl Iterator<Item = RecordLine>, at: f32, by: i32) -> Option<f32> {
    let starts = lines.map(|l| l.start).filter(|s| *s >= 0.0);
    if by > 0 { starts.filter(|s| *s > at + 0.05).reduce(f32::min) } else { Some(starts.filter(|s| *s < at - 1.0).fold(0.0, f32::max)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f32, end: f32, color: i32) -> RecordLine {
        RecordLine { start, end, color, ..Default::default() }
    }

    #[test]
    fn parts_join_one_voice_and_keep_silence() {
        let l = [line(0.0, 10.0, 0), line(10.0, 20.0, 0), line(30.0, 60.0, 2), line(-1.0, -1.0, 3)];
        let p: Vec<_> = parts(&l, 60.0).iter().map(|p| (p.start.round(), p.end.round(), p.who)).collect();
        assert_eq!(p, [(0.0, 20.0, 0), (30.0, 60.0, 2)]);
        assert!(parts(&l, 0.0).is_empty());
    }

    #[test]
    fn parts_stay_few_in_a_long_record_and_do_not_pass_its_end() {
        let l: Vec<_> = (0..9000).map(|i| line(i as f32, i as f32 + 1.0, i % 3)).collect();
        let p = parts(&l, 8000.0);
        assert!(!p.is_empty() && p.len() <= CELLS, "{}", p.len());
        assert!(p.windows(2).all(|w| w[0].end <= w[1].start) && p.last().unwrap().end <= 8000.5);
    }

    #[test]
    fn the_line_heard_and_the_steps() {
        let l = [line(-1.0, -1.0, 0), line(2.0, 10.0, 0), line(3.0, 4.0, 1), line(12.0, 14.0, 0)];
        let at = |t| line_at(l.iter().cloned(), t);
        assert_eq!([at(1.0), at(2.5), at(3.5), at(6.0), at(11.0), at(13.0)], [-1, 1, 2, 1, 2, 3]);
        let go = |t, by| step(l.iter().cloned(), t, by);
        assert_eq!((go(2.0, 1), go(13.0, 1)), (Some(3.0), None));
        assert_eq!((go(12.5, -1), go(13.5, -1), go(1.0, -1)), (Some(3.0), Some(12.0), Some(0.0)));
    }
}
