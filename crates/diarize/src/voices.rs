//! Which turns belong to one voice. The diarizer groups pieces of a few seconds, so on a real call one person, whose
//! loudness, distance and line change, comes out as many speakers. Here whole turns are compared by their voice
//! fingerprints: long turns are joined into voices by the average fingerprint, short ones go to the nearest voice.
//! Constants measured for 3dspeaker-campp-vox (dev-docs/results/2026-12-15-voice-joining.md).

/// Averages at least this alike (cosine) are one voice. Below 0.70 test calls lose a speaker, from 0.74 one person
/// splits in two.
const SAME: f32 = 0.71;
/// Turns from this length on make the voices; a shorter one has too little sound for a steady fingerprint.
const LONG_S: f32 = 2.0;
/// A voice speaks at least this long over its long turns; less is a stray piece of another voice.
const MAIN_S: f32 = 6.0;
/// A turn under TINY_S goes only to a voice heard within NEAR_S of it.
const TINY_S: f32 = 0.8;
const NEAR_S: f32 = 120.0;

#[derive(Clone, Debug)]
pub struct Piece {
    pub start: f32,
    pub end: f32,
    /// empty: too short for one
    pub voice: Vec<f32>,
}

impl Piece {
    fn len(&self) -> f32 {
        self.end - self.start
    }
}

struct Voice {
    sum: Vec<f32>,
    seconds: f32,
    pieces: Vec<usize>,
}

fn unit(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter().map(|x| x / n).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Joins the two most alike voices again and again while they are at least `same` alike.
fn group(long: &[(usize, f32, Vec<f32>)], same: f32) -> Vec<Voice> {
    let mut v: Vec<Voice> = long
        .iter()
        .map(|(i, s, u)| Voice { sum: u.iter().map(|x| x * s).collect(), seconds: *s, pieces: vec![*i] })
        .collect();
    let mut mean: Vec<Vec<f32>> = long.iter().map(|l| l.2.clone()).collect();
    let mut alike: Vec<Vec<f32>> = mean.iter().map(|a| mean.iter().map(|b| dot(a, b)).collect()).collect();
    loop {
        let mut best = (same, 0, 0);
        for (a, row) in alike.iter().enumerate() {
            for (b, &s) in row.iter().enumerate().skip(a + 1) {
                if s >= best.0 && (best.2 == 0 || s > best.0) {
                    best = (s, a, b);
                }
            }
        }
        let (_, a, b) = best;
        if b == 0 {
            return v;
        }
        let gone = v.remove(b);
        mean.remove(b);
        alike.remove(b);
        for row in &mut alike {
            row.remove(b);
        }
        v[a].sum.iter_mut().zip(&gone.sum).for_each(|(x, y)| *x += y);
        v[a].seconds += gone.seconds;
        v[a].pieces.extend(gone.pieces);
        mean[a] = unit(&v[a].sum);
        for i in 0..v.len() {
            let s = dot(&mean[a], &mean[i]);
            alike[a][i] = s;
            alike[i][a] = s;
        }
    }
}

/// A voice number for every piece. `count`: how many voices there are; 0: as many as are found.
pub fn join(pieces: &[Piece], count: usize) -> Vec<usize> {
    let long: Vec<(usize, f32, Vec<f32>)> = pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| p.len() >= LONG_S && !p.voice.is_empty())
        .map(|(i, p)| (i, p.len(), unit(&p.voice)))
        .collect();
    if long.is_empty() || count == 1 {
        return vec![0; pieces.len()];
    }
    let mut same = SAME;
    let mut voices = loop {
        let v = group(&long, same);
        let main = v.iter().filter(|v| v.seconds >= MAIN_S).count();
        // fewer voices than there are: some were joined, so ask for more likeness
        if main >= count || same > 0.93 {
            break v;
        }
        same += 0.03;
    };
    voices.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    let main = if count > 0 { count } else { voices.iter().filter(|v| v.seconds >= MAIN_S).count().max(1) };
    let stray = voices.split_off(main.min(voices.len()));
    let mean: Vec<Vec<f32>> = voices.iter().map(|v| unit(&v.sum)).collect();
    let nearest = |u: &[f32], among: &dyn Fn(usize) -> bool| {
        (0..mean.len()).filter(|&k| among(k)).max_by(|&a, &b| dot(u, &mean[a]).total_cmp(&dot(u, &mean[b])))
    };

    let mut of: Vec<Option<usize>> = vec![None; pieces.len()];
    for (k, v) in voices.iter().enumerate() {
        v.pieces.iter().for_each(|&i| of[i] = Some(k));
    }
    for v in &stray {
        let k = nearest(&unit(&v.sum), &|_| true);
        v.pieces.iter().for_each(|&i| of[i] = k);
    }
    let known: Vec<(usize, usize)> = long.iter().filter_map(|l| Some((l.0, of[l.0]?))).collect();
    let gap = |a: &Piece, b: &Piece| (b.start - a.end).max(a.start - b.end).max(0.0);
    pieces
        .iter()
        .zip(&of)
        .map(|(p, k)| {
            if let Some(k) = k {
                return *k;
            }
            let beside = || known.iter().min_by(|a, b| gap(p, &pieces[a.0]).total_cmp(&gap(p, &pieces[b.0]))).map(|x| x.1);
            if p.voice.is_empty() {
                return beside().unwrap_or(0);
            }
            let u = unit(&p.voice);
            let near = |k: usize| known.iter().any(|&(i, v)| v == k && gap(p, &pieces[i]) <= NEAR_S);
            let close = if p.len() < TINY_S { nearest(&u, &near) } else { None };
            close.or_else(|| nearest(&u, &|_| true)).unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(start: f32, len: f32, voice: &[f32]) -> Piece {
        Piece { start, end: start + len, voice: voice.to_vec() }
    }

    const A: [f32; 3] = [1.0, 0.0, 0.0];
    const A2: [f32; 3] = [0.8, 0.6, 0.0]; // 0.8 like A
    const B: [f32; 3] = [0.0, 0.0, 1.0];

    #[test]
    fn alike_turns_are_one_voice_and_others_stay_apart() {
        assert_eq!(join(&[p(0.0, 5.0, &A), p(6.0, 7.0, &B), p(14.0, 4.0, &A2)], 0), [0, 1, 0]);
    }

    #[test]
    fn a_stray_piece_is_no_voice_of_its_own() {
        assert_eq!(join(&[p(0.0, 9.0, &A), p(10.0, 3.0, &[0.3, 0.9, 0.3])], 0), [0, 0]);
    }

    #[test]
    fn short_turns_go_to_the_voice_they_sound_like() {
        let t = [p(0.0, 9.0, &A), p(10.0, 8.0, &B), p(19.0, 1.0, &[0.2, 0.5, 0.4]), p(20.5, 0.4, &[])];
        assert_eq!(join(&t, 0), [0, 1, 1, 1]);
    }

    #[test]
    fn a_tiny_turn_goes_to_a_voice_heard_around_it() {
        let t = [p(0.0, 9.0, &A), p(1000.0, 8.0, &B), p(1010.0, 0.6, &[0.5, 0.8, 0.3])];
        assert_eq!(join(&t, 0), [0, 1, 1], "the first voice spoke a quarter of an hour ago");
    }

    #[test]
    fn a_told_count_is_kept() {
        let t = [p(0.0, 9.0, &A), p(10.0, 8.0, &A2), p(20.0, 7.0, &B)];
        assert_eq!(join(&t, 0), [0, 0, 1]);
        assert_eq!(join(&t, 1), [0, 0, 0]);
        assert_eq!(join(&t, 2), [0, 0, 1]);
        assert_eq!(join(&t, 3), [0, 1, 2]);
    }

    #[test]
    fn no_long_turn_is_one_voice() {
        assert_eq!(join(&[p(0.0, 1.0, &A), p(2.0, 1.0, &B)], 0), [0, 0]);
        assert!(join(&[], 0).is_empty());
    }
}
