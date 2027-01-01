pub(crate) fn matches_query(title: &str, project: &str, preview: &str, query: &str) -> bool {
    let query = query.trim();
    query.is_empty()
        || SearchText::chat(title, project, preview, "", "")
            .score(&query.to_lowercase())
            .is_some()
}

pub(super) enum SearchText {
    Chat {
        title: String,
        project: String,
        task: String,
        branch: String,
        preview: String,
    },
    Command(String),
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Score {
    fuzzy: usize,
    non_prefix: usize,
    distance: usize,
}

impl Score {
    fn include(&mut self, term: Self) {
        self.fuzzy += term.fuzzy;
        self.non_prefix += term.non_prefix;
        self.distance += term.distance;
    }
}

impl SearchText {
    pub(super) fn chat(
        title: &str,
        project: &str,
        preview: &str,
        task: &str,
        branch: &str,
    ) -> Self {
        Self::Chat {
            title: title.to_lowercase(),
            project: project.to_lowercase(),
            task: task.to_lowercase(),
            branch: branch.to_lowercase(),
            preview: preview.to_lowercase(),
        }
    }

    pub(super) fn score(&self, query: &str) -> Option<(Score, Option<usize>)> {
        let mut score = Score::default();
        match self {
            Self::Command(text) => {
                let terms = query.strip_prefix('>').unwrap_or(query);
                for term in terms.split_whitespace() {
                    if term.starts_with('@') {
                        return None;
                    }
                    score.include(rank(text, term)?);
                }
                Some((score, None))
            }
            Self::Chat { .. } if query.starts_with('>') => None,
            Self::Chat {
                title,
                project,
                task,
                branch,
                preview,
            } => {
                let mut excerpt = None;
                for (index, term) in query.split_whitespace().enumerate() {
                    if let Some(name) = term.strip_prefix('@') {
                        rank(project, name)?;
                        continue;
                    }
                    let header = rank(title, term)
                        .into_iter()
                        .chain(rank(project, term))
                        .chain(rank(task, term))
                        .chain(rank(branch, term))
                        .min();
                    if let Some(hit) = header.filter(|hit| hit.fuzzy == 0) {
                        score.include(hit);
                        continue;
                    }
                    let hit = rank(preview, term).into_iter().chain(header).min()?;
                    if hit.fuzzy == 0 {
                        // Case folding may change byte offsets. Keep the original token index.
                        excerpt.get_or_insert(index);
                    }
                    score.include(hit);
                }
                Some((score, excerpt))
            }
        }
    }
}

// Prefer exact phrases, then compact subsequences (e.g. “字体回退” → “字体中文回退”).
fn rank(value: &str, term: &str) -> Option<Score> {
    if let Some(start) = value.find(term) {
        return Some(Score {
            fuzzy: 0,
            non_prefix: usize::from(start != 0),
            distance: start,
        });
    }
    let mut chars = value.char_indices();
    let mut first = None;
    let mut end = 0;
    for next in term.chars() {
        end = chars.find(|(_, ch)| *ch == next)?.0;
        first.get_or_insert(end);
    }
    Some(Score {
        fuzzy: 1,
        non_prefix: 1,
        distance: end - first.unwrap(),
    })
}
