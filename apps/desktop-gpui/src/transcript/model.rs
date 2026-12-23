use std::ops::Range;

use frameever_project::filler_words::{FillerWord, detect_filler_words, normalize_word};
use frameever_project::{
    CaptionWord, CaptionsData, ClipSpan, HoldEdge, TimeMap, TimelineConfiguration,
};
use gpui::SharedString;

use super::energy::EnergyEnvelope;

const PARAGRAPH_PAUSE: f64 = 1.6;
const SENTENCE_PARAGRAPH_PAUSE: f64 = 0.7;
const SOFT_PARAGRAPH_WORDS: usize = 70;
const HARD_PARAGRAPH_WORDS: usize = 140;
const ACTIVE_WORD_LINGER: f64 = 0.25;
pub const WORD_TRIM_MIN: f64 = 0.25;
const WORD_EDGE_SLACK: f64 = 0.08;
const MIN_VOICED: f64 = 0.04;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub words: Range<usize>,
    pub text: SharedString,
    pub spans: Vec<Range<usize>>,
}

impl Paragraph {
    pub fn word_at_byte(&self, byte: usize) -> usize {
        let local = self
            .spans
            .partition_point(|span| span.end < byte)
            .min(self.spans.len().saturating_sub(1));
        self.words.start + local
    }

    pub fn span(&self, word: usize) -> Option<Range<usize>> {
        self.spans.get(word.checked_sub(self.words.start)?).cloned()
    }
}

#[derive(Clone)]
pub struct TranscriptDoc {
    pub words: Vec<Word>,
    pub voiced: Vec<Range<f64>>,
    pub paragraphs: Vec<Paragraph>,
    pub paragraph_of: Vec<u32>,
    pub fillers: Vec<FillerWord>,
    pub filler_of: Vec<u32>,
    pub signature: u64,
}

pub const NO_FILLER: u32 = u32::MAX;

fn attaches_to_previous(text: &str) -> bool {
    text.chars().next().is_some_and(|first| {
        matches!(
            first,
            ',' | '.'
                | '!'
                | '?'
                | ';'
                | ':'
                | '%'
                | ')'
                | ']'
                | '}'
                | '\''
                | '’'
                | '、'
                | '。'
                | '！'
                | '？'
                | '；'
                | '：'
                | '，'
        )
    })
}

fn ends_sentence(text: &str) -> bool {
    let trimmed = text.trim_end_matches(['"', '\'', '”', '’', ')']);
    trimmed.ends_with(['.', '!', '?', '。', '！', '？', '…'])
}

fn ends_clause(text: &str) -> bool {
    ends_sentence(text) || text.ends_with([',', ';', ':', '—', '-', '，'])
}

pub fn captions_signature(captions: Option<&CaptionsData>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    if let Some(captions) = captions {
        captions.source_timed.hash(&mut hasher);
        captions.segments.len().hash(&mut hasher);
        for segment in &captions.segments {
            segment.words.len().hash(&mut hasher);
            for word in &segment.words {
                word.text.hash(&mut hasher);
                word.start.to_bits().hash(&mut hasher);
                word.end.to_bits().hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

pub fn flatten_words(captions: &CaptionsData) -> Vec<Word> {
    flatten(captions, None)
}

pub fn word_sources(captions: &CaptionsData) -> (Vec<Word>, Vec<Vec<(usize, usize)>>) {
    let mut sources = Vec::new();
    let words = flatten(captions, Some(&mut sources));
    (words, sources)
}

fn flatten(
    captions: &CaptionsData,
    mut sources: Option<&mut Vec<Vec<(usize, usize)>>>,
) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut raw: Vec<(&str, f64, f64, (usize, usize))> = captions
        .segments
        .iter()
        .enumerate()
        .flat_map(|(segment_index, segment)| {
            segment
                .words
                .iter()
                .enumerate()
                .map(move |(word_index, word)| (word, (segment_index, word_index)))
        })
        .filter_map(|(word, source)| {
            let text = word.text.trim();
            let (start, end) = (f64::from(word.start), f64::from(word.end));
            (!text.is_empty() && start.is_finite() && end.is_finite()).then_some((
                text,
                start,
                end.max(start),
                source,
            ))
        })
        .collect();
    raw.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (text, start, end, source) in raw {
        let spoken = !normalize_word(text).is_empty();
        match words.last_mut() {
            Some(previous) if !spoken || attaches_to_previous(text) => {
                previous.text.push_str(text);
                if spoken {
                    previous.end = previous.end.max(end);
                }
                if let Some(last) = sources.as_mut().and_then(|sources| sources.last_mut()) {
                    last.push(source);
                }
            }
            _ if !spoken => {}
            _ => {
                words.push(Word {
                    text: text.to_string(),
                    start,
                    end,
                });
                if let Some(sources) = sources.as_mut() {
                    sources.push(vec![source]);
                }
            }
        }
    }
    words
}

fn build_paragraphs(words: &[Word]) -> Vec<Range<usize>> {
    let mut paragraphs = Vec::new();
    let mut start = 0;
    for index in 1..words.len() {
        let previous = &words[index - 1];
        let gap = words[index].start - previous.end;
        let length = index - start;
        let sentence = ends_sentence(&previous.text);
        let breaks = gap >= PARAGRAPH_PAUSE
            || (sentence && gap >= SENTENCE_PARAGRAPH_PAUSE)
            || (sentence && length >= SOFT_PARAGRAPH_WORDS)
            || (length >= HARD_PARAGRAPH_WORDS && (ends_clause(&previous.text) || gap >= 0.3))
            || length >= HARD_PARAGRAPH_WORDS * 2;
        if breaks {
            paragraphs.push(start..index);
            start = index;
        }
    }
    if start < words.len() {
        paragraphs.push(start..words.len());
    }
    paragraphs
}

impl TranscriptDoc {
    pub fn build(captions: &CaptionsData) -> Self {
        let words = flatten_words(captions);
        let tokens: Vec<CaptionWord> = words
            .iter()
            .map(|word| CaptionWord {
                text: word.text.clone(),
                start: word.start as f32,
                end: word.end as f32,
            })
            .collect();
        let fillers = detect_filler_words(&tokens);
        let mut filler_of = vec![NO_FILLER; words.len()];
        for (index, filler) in fillers.iter().enumerate() {
            for slot in &mut filler_of[filler.words.clone()] {
                *slot = index as u32;
            }
        }

        let ranges = build_paragraphs(&words);
        let mut paragraph_of = vec![0u32; words.len()];
        let paragraphs = ranges
            .into_iter()
            .enumerate()
            .map(|(index, range)| {
                let mut text = String::new();
                let mut spans = Vec::with_capacity(range.len());
                for word in &words[range.clone()] {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    let start = text.len();
                    text.push_str(&word.text);
                    spans.push(start..text.len());
                }
                for slot in &mut paragraph_of[range.clone()] {
                    *slot = index as u32;
                }
                Paragraph {
                    words: range,
                    text: text.into(),
                    spans,
                }
            })
            .collect();

        Self {
            voiced: words.iter().map(|word| word.start..word.end).collect(),
            words,
            paragraphs,
            paragraph_of,
            fillers,
            filler_of,
            signature: captions_signature(Some(captions)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn paragraph_of(&self, word: usize) -> usize {
        self.paragraph_of.get(word).copied().unwrap_or(0) as usize
    }

    pub fn word_at_source(&self, source: f64) -> Option<usize> {
        let index = self
            .voiced
            .partition_point(|span| span.start <= source)
            .checked_sub(1)?;
        let span = &self.voiced[index];
        (source <= span.end.max(span.start) + ACTIVE_WORD_LINGER).then_some(index)
    }

    pub fn refine_voiced(&mut self, energy: Option<&EnergyEnvelope>) {
        self.voiced = match energy {
            Some(energy) => voiced_spans(&self.words, energy),
            None => self.words.iter().map(|word| word.start..word.end).collect(),
        };
    }

    pub fn filler(&self, word: usize) -> Option<&FillerWord> {
        let index = *self.filler_of.get(word)?;
        (index != NO_FILLER).then(|| &self.fillers[index as usize])
    }

    pub fn text_of(&self, words: Range<usize>) -> String {
        let mut text = String::new();
        for word in &self.words[words] {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
        text
    }
}

pub struct TranscriptEdl {
    pub kept: Vec<bool>,
    pub map: TimeMap,
    pub kept_ranges: Vec<Range<f64>>,
    pub cut_runs: Vec<Range<usize>>,
    pub kept_count: usize,
}

pub fn voiced_spans(words: &[Word], energy: &EnergyEnvelope) -> Vec<Range<f64>> {
    words
        .iter()
        .map(|word| {
            let (mut start, mut end) = (word.start, word.end);
            if end - start < WORD_TRIM_MIN + MIN_VOICED {
                return start..end;
            }
            let silences = energy.silences_overlapping(start..end);
            if let Some(cover) = silences.iter().find(|silence| {
                silence.start <= start + WORD_EDGE_SLACK && silence.end >= end - WORD_EDGE_SLACK
            }) {
                let point = cover.start.clamp(start, end);
                return point..point;
            }
            if let Some(head) = silences.first()
                && head.start <= start + WORD_EDGE_SLACK
                && head.end - start >= WORD_TRIM_MIN
                && head.end + MIN_VOICED <= end
            {
                start = head.end;
            }
            if let Some(tail) = silences.last()
                && tail.end >= end - WORD_EDGE_SLACK
                && end - tail.start >= WORD_TRIM_MIN
                && tail.start - MIN_VOICED >= start
            {
                end = tail.start;
            }
            start..end
        })
        .collect()
}

pub fn merge_ranges(mut ranges: Vec<Range<f64>>) -> Vec<Range<f64>> {
    ranges.retain(|range| range.end > range.start);
    ranges.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut merged: Vec<Range<f64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end + 1e-9 => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

impl TranscriptEdl {
    pub fn build(
        doc: &TranscriptDoc,
        timeline: &TimelineConfiguration,
        recording_durations: &[f64],
    ) -> Self {
        let map = TimeMap::of_joined_recordings(timeline, recording_durations);
        let kept_ranges = kept_ranges(&map.clips);
        let mut kept = Vec::with_capacity(doc.voiced.len());
        let mut cursor = 0;
        for word in &doc.voiced {
            while kept_ranges
                .get(cursor)
                .is_some_and(|range| range.end <= word.start)
            {
                cursor += 1;
            }
            let duration = word.end - word.start;
            let is_kept = if duration <= 1e-6 {
                kept_ranges
                    .get(cursor)
                    .is_some_and(|range| range.start <= word.start && word.start < range.end)
            } else {
                let covered: f64 = kept_ranges[cursor.min(kept_ranges.len())..]
                    .iter()
                    .take_while(|range| range.start < word.end)
                    .map(|range| (range.end.min(word.end) - range.start.max(word.start)).max(0.0))
                    .sum();
                covered >= duration * 0.5
            };
            kept.push(is_kept);
        }

        let mut cut_runs = Vec::new();
        let mut run_start = None;
        for (index, is_kept) in kept.iter().enumerate() {
            match (run_start, is_kept) {
                (None, false) => run_start = Some(index),
                (Some(start), true) => {
                    cut_runs.push(start..index);
                    run_start = None;
                }
                _ => {}
            }
        }
        if let Some(start) = run_start {
            cut_runs.push(start..kept.len());
        }

        Self {
            kept_count: kept.iter().filter(|kept| **kept).count(),
            kept,
            map,
            kept_ranges,
            cut_runs,
        }
    }

    pub fn is_kept(&self, word: usize) -> bool {
        self.kept.get(word).copied().unwrap_or(false)
    }

    pub fn cut_run_of(&self, word: usize) -> Option<usize> {
        let index = self.cut_runs.partition_point(|run| run.end <= word);
        self.cut_runs
            .get(index)
            .filter(|run| run.contains(&word))
            .map(|_| index)
    }

    pub fn source_to_output(&self, source: f64) -> Option<f64> {
        let mapping = self
            .map
            .clips
            .iter()
            .find(|mapping| mapping.source_start <= source && source < mapping.source_end)
            .or_else(|| {
                self.map
                    .clips
                    .iter()
                    .find(|mapping| (mapping.source_end - source).abs() < 1e-9)
            })?;
        Some(
            self.map
                .output_at(mapping.effective_at(source), HoldEdge::AfterHold),
        )
    }

    pub fn audible_part(&self, span: &Range<f64>) -> Option<Range<f64>> {
        let first = self
            .kept_ranges
            .partition_point(|range| range.end <= span.start);
        let mut heard: Option<Range<f64>> = None;
        for range in self.kept_ranges[first..]
            .iter()
            .take_while(|range| range.start < span.end)
        {
            let start = range.start.max(span.start);
            let end = range.end.min(span.end);
            if end > start {
                heard = Some(heard.map_or(start, |heard| heard.start)..end);
            }
        }
        heard
    }

    pub fn output_start_of(&self, word: &Range<f64>) -> Option<f64> {
        self.source_to_output(word.start).or_else(|| {
            let index = self
                .kept_ranges
                .partition_point(|range| range.end <= word.start);
            let range = self.kept_ranges.get(index)?;
            if range.start >= word.end {
                return None;
            }
            self.source_to_output(range.start.max(word.start))
        })
    }

    pub fn output_end_of(&self, word: &Range<f64>) -> Option<f64> {
        self.source_to_output(word.end).or_else(|| {
            let index = self
                .kept_ranges
                .partition_point(|range| range.start < word.end)
                .checked_sub(1)?;
            let range = &self.kept_ranges[index];
            if range.end <= word.start {
                return None;
            }
            self.source_to_output(range.end.min(word.end))
        })
    }

    pub fn source_pieces(&self, output: Range<f64>) -> Option<Vec<Range<f64>>> {
        if self
            .map
            .holds
            .iter()
            .any(|(start, end)| *start < output.end && output.start < *end)
        {
            return None;
        }
        let from = self.map.effective_at(output.start);
        let until = from + (output.end - output.start);
        let first = self
            .map
            .clips
            .partition_point(|mapping| mapping.effective_end() <= from + 1e-9);
        let mut pieces = Vec::new();
        let mut previous_end: Option<f64> = None;
        for mapping in &self.map.clips[first..] {
            if mapping.effective_start >= until - 1e-9 {
                break;
            }
            if previous_end.is_some_and(|end| mapping.effective_start < end - 1e-6) {
                return None;
            }
            let start = from.max(mapping.effective_start);
            let end = until.min(mapping.effective_end());
            if end > start {
                pieces.push(mapping.source_at(start)..mapping.source_at(end));
            }
            previous_end = Some(mapping.effective_end());
        }
        Some(pieces)
    }

    pub fn output_to_source(&self, output: f64) -> Option<f64> {
        let effective = self.map.effective_at(output);
        self.map
            .clip_at(effective)
            .map(|clip| clip.source_at(effective))
    }

    pub fn hole_around(&self, source: f64) -> Option<Range<f64>> {
        hole_around(&self.kept_ranges, source)
    }
}

pub fn kept_ranges(mappings: &[ClipSpan]) -> Vec<Range<f64>> {
    merge_ranges(
        mappings
            .iter()
            .map(|mapping| mapping.source_start..mapping.source_end)
            .collect(),
    )
}

pub fn hole_around(kept_ranges: &[Range<f64>], source: f64) -> Option<Range<f64>> {
    let after = kept_ranges.partition_point(|range| range.start <= source);
    if after > 0 && kept_ranges[after - 1].end > source {
        return None;
    }
    let start = after
        .checked_sub(1)
        .map_or(f64::NEG_INFINITY, |before| kept_ranges[before].end);
    let end = kept_ranges
        .get(after)
        .map_or(f64::INFINITY, |range| range.start);
    Some(start..end)
}
