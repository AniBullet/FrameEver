pub(crate) const BUNDLED: &str = include_str!("../../../CHANGELOG.md");
pub(crate) const MAX_HIGHLIGHTS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Highlight {
    pub title: String,
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Group {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    pub headline: String,
    pub headline_en: String,
    pub highlights: Vec<Highlight>,
    pub highlights_en: Vec<Highlight>,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub version: String,
    pub date: String,
    pub notes: Notes,
}

pub(crate) fn parse(text: &str) -> Vec<Section> {
    let text = text.replace("\r\n", "\n");
    let mut sections: Vec<(Section, String)> = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let (version, date) = heading.split_once('—').unwrap_or((heading, ""));
            sections.push((
                Section {
                    version: version.trim().trim_matches(['[', ']']).to_string(),
                    date: date.trim().to_string(),
                    notes: Notes::default(),
                },
                String::new(),
            ));
        } else if let Some((_, body)) = sections.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    sections
        .into_iter()
        .map(|(mut section, body)| {
            section.notes = parse_notes(&body);
            section
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Block {
    Preamble,
    Highlights,
    HighlightsEn,
    Group,
}

pub(crate) fn parse_notes(body: &str) -> Notes {
    let mut notes = Notes::default();
    let mut block = Block::Preamble;
    let mut headline: Vec<String> = Vec::new();
    let mut headline_en: Vec<String> = Vec::new();
    for line in body.replace("\r\n", "\n").lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("### ") {
            let heading = heading.trim();
            block = match heading {
                "亮点" => Block::Highlights,
                "Highlights" => Block::HighlightsEn,
                _ => {
                    notes.groups.push(Group {
                        heading: heading.to_string(),
                        items: Vec::new(),
                    });
                    Block::Group
                }
            };
            continue;
        }
        let bullet = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "));
        match block {
            Block::Preamble => match bullet {
                Some(item) => {
                    if notes.groups.is_empty() {
                        notes.groups.push(Group::default());
                    }
                    notes.groups[0].items.push(plain(item));
                    block = Block::Group;
                }
                None => headline.push(plain(trimmed)),
            },
            Block::Highlights => {
                if let Some(highlight) = bullet.and_then(highlight) {
                    notes.highlights.push(highlight);
                }
            }
            Block::HighlightsEn => match bullet {
                Some(item) => {
                    if let Some(highlight) = highlight(item) {
                        notes.highlights_en.push(highlight);
                    }
                }
                None => headline_en.push(plain(trimmed)),
            },
            Block::Group => {
                if let Some(group) = notes.groups.last_mut() {
                    group.items.push(plain(bullet.unwrap_or(trimmed)));
                }
            }
        }
    }
    notes.headline = headline.join(" ");
    notes.headline_en = headline_en.join(" ");
    notes
}

fn highlight(item: &str) -> Option<Highlight> {
    let rest = item.trim().strip_prefix("**")?;
    let (title, rest) = rest.split_once("**")?;
    let line = rest.trim_start().strip_prefix(['：', ':'])?.trim();
    (!title.trim().is_empty() && !line.is_empty()).then(|| Highlight {
        title: title.trim().to_string(),
        line: plain(line),
    })
}

fn plain(text: &str) -> String {
    let mut text = text.replace("**", "").replace('`', "");
    while let (Some(open), Some(mid)) = (text.find('['), text.find("](")) {
        let Some(close) = text[mid..].find(')').map(|offset| mid + offset) else {
            break;
        };
        if open >= mid {
            break;
        }
        let label = text[open + 1..mid].to_string();
        text.replace_range(open..=close, &label);
    }
    text.trim().to_string()
}

impl Notes {
    pub(crate) fn highlights_for(&self, english: bool) -> &[Highlight] {
        let list = if english && !self.highlights_en.is_empty() {
            &self.highlights_en
        } else {
            &self.highlights
        };
        &list[..list.len().min(MAX_HIGHLIGHTS)]
    }

    pub(crate) fn headline_for(&self, english: bool) -> &str {
        if english && !self.headline_en.is_empty() {
            &self.headline_en
        } else {
            &self.headline
        }
    }

    pub(crate) fn change_count(&self) -> usize {
        self.groups.iter().map(|group| group.items.len()).sum()
    }
}

pub(crate) fn section_for<'a>(sections: &'a [Section], version: &str) -> Option<&'a Section> {
    sections.iter().find(|section| section.version == version)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog

intro

---

## [1.2.0] — 未发布

对比轨来了。

### 亮点
- **对比轨**：主轨下方再放一个片段
- **空白项目**：不用先录制就能新建，预设里有 **8 个风格**

### Highlights
Compare two clips.

- **Comparison track**: play a second clip under the main track
- **Blank projects**: start without a recording

### 新增
- 对比轨：在主轨下方播放第二个片段
- 新建空白项目，见 [说明](https://example.com)

### 修复
- 字形丢失 `atlas`

---

## [1.1.6] — 2026-12-01

录制区域可以跨多块显示器。

### 新增
- 跨屏框选

---

## [1.0.0] — 2026-11-19
- 旧格式的一行
";

    #[test]
    fn versions_dates_and_headlines_are_read() {
        let sections = parse(SAMPLE);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].version, "1.2.0");
        assert_eq!(sections[0].date, "未发布");
        assert_eq!(sections[0].notes.headline, "对比轨来了。");
        assert_eq!(sections[1].version, "1.1.6");
        assert_eq!(sections[1].date, "2026-12-01");
        assert_eq!(sections[1].notes.headline, "录制区域可以跨多块显示器。");
    }

    #[test]
    fn highlights_are_read_in_both_languages() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(
            notes.highlights,
            vec![
                Highlight {
                    title: "对比轨".into(),
                    line: "主轨下方再放一个片段".into()
                },
                Highlight {
                    title: "空白项目".into(),
                    line: "不用先录制就能新建，预设里有 8 个风格".into()
                },
            ]
        );
        assert_eq!(notes.highlights_en.len(), 2);
        assert_eq!(notes.highlights_en[0].title, "Comparison track");
        assert_eq!(notes.highlights_en[1].line, "start without a recording");
        assert_eq!(notes.headline_en, "Compare two clips.");
    }

    #[test]
    fn the_ui_language_picks_its_block_and_falls_back_to_chinese() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(notes.highlights_for(true)[0].title, "Comparison track");
        assert_eq!(notes.highlights_for(false)[0].title, "对比轨");
        assert_eq!(notes.headline_for(true), "Compare two clips.");
        assert_eq!(notes.headline_for(false), "对比轨来了。");
        let without_english = parse_notes("概括\n\n### 亮点\n- **一**：甲\n");
        assert_eq!(without_english.highlights_for(true)[0].title, "一");
        assert_eq!(without_english.headline_for(true), "概括");
    }

    #[test]
    fn groups_keep_their_headings_and_drop_markdown() {
        let notes = &parse(SAMPLE)[0].notes;
        assert_eq!(notes.groups.len(), 2);
        assert_eq!(notes.groups[0].heading, "新增");
        assert_eq!(
            notes.groups[0].items,
            vec![
                "对比轨：在主轨下方播放第二个片段".to_string(),
                "新建空白项目，见 说明".to_string(),
            ]
        );
        assert_eq!(notes.groups[1].heading, "修复");
        assert_eq!(notes.groups[1].items, vec!["字形丢失 atlas".to_string()]);
        assert_eq!(notes.change_count(), 3);
    }

    #[test]
    fn a_section_without_highlights_has_none_and_old_bullets_form_one_group() {
        let sections = parse(SAMPLE);
        assert!(sections[1].notes.highlights.is_empty());
        assert!(sections[1].notes.highlights_for(true).is_empty());
        assert_eq!(sections[2].version, "1.0.0");
        assert_eq!(sections[2].notes.groups.len(), 1);
        assert_eq!(sections[2].notes.groups[0].heading, "");
        assert_eq!(sections[2].notes.groups[0].items, vec!["旧格式的一行"]);
    }

    #[test]
    fn highlights_stop_at_five() {
        let lines: String = (0..7)
            .map(|index| format!("- **标题{index}**：一句话\n"))
            .collect();
        let notes = parse_notes(&format!("### 亮点\n{lines}"));
        assert_eq!(notes.highlights_for(false).len(), MAX_HIGHLIGHTS);
    }

    #[test]
    fn release_notes_without_a_version_heading_parse_the_same_way() {
        let body = "概括。\n\n### 亮点\n- **甲**：乙\n\n### 改进\n- 一\n- 二\n";
        let notes = parse_notes(body);
        assert_eq!(notes.headline, "概括。");
        assert_eq!(notes.highlights.len(), 1);
        assert_eq!(notes.groups[0].items.len(), 2);
    }

    #[test]
    fn a_crlf_changelog_parses_like_an_lf_one() {
        let crlf = SAMPLE.replace('\n', "\r\n");
        assert_eq!(parse(&crlf), parse(SAMPLE));
    }

    #[test]
    fn a_version_is_found_by_its_number() {
        let sections = parse(SAMPLE);
        assert_eq!(
            section_for(&sections, "1.1.6").map(|section| section.date.as_str()),
            Some("2026-12-01")
        );
        assert!(section_for(&sections, "9.9.9").is_none());
    }

    #[test]
    fn the_bundled_changelog_has_five_highlights_for_the_newest_version() {
        let sections = parse(BUNDLED);
        let newest = &sections[0].notes;
        assert_eq!(newest.highlights.len(), MAX_HIGHLIGHTS);
        assert_eq!(newest.highlights_en.len(), MAX_HIGHLIGHTS);
        assert!(!newest.headline.is_empty());
        assert!(!newest.headline_en.is_empty());
        assert!(newest.groups.iter().any(|group| group.heading == "新增"));
        assert!(sections.len() > 10);
    }
}
