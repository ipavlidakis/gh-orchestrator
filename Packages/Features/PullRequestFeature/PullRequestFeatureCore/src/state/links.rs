use super::*;

impl State {
    pub fn resolve(&mut self, mut digest: impl FnMut(&str) -> Option<String>) -> Option<String> {
        match self.pending.clone()? {
            Anchor::Comment(anchor) => {
                let found = self
                    .activity
                    .rows
                    .iter()
                    .find_map(|row| {
                        let url = row.url.as_deref()?;
                        matches_comment(url, &self.link, &anchor).then(|| row.id.clone())
                    })
                    .or_else(|| {
                        self.replies
                            .values()
                            .flat_map(|list| &list.rows)
                            .find_map(|row| {
                                matches_comment(&row.url, &self.link, &anchor)
                                    .then(|| row.id.clone())
                            })
                    });
                if let Some(id) = found {
                    self.comment_focus = Some(id);
                    self.comment_navigation += 1;
                    self.pending = None;
                } else {
                    let mut resources = vec![Resource::Activity, Resource::Threads];
                    // Once the thread catalog is present, follow reply pages serially.
                    if anchor.starts_with("discussion_r")
                        && self.anchor_replies < ANCHOR_REPLY_LIMIT
                        && let Some((id, _)) = self.replies.iter().find(|(id, list)| {
                            list.paging.next.is_some()
                                && !self.errors.contains_key(&Resource::Replies((*id).clone()))
                        })
                    {
                        resources.push(Resource::Replies(id.clone()));
                    }
                    let mut waiting = false;
                    for resource in resources {
                        waiting |= self.loading(&resource);
                        if !self.loading(&resource) && !self.errors.contains_key(&resource) {
                            self.next(resource.clone());
                            let queued = self.loading(&resource);
                            if queued && matches!(resource, Resource::Replies(_)) {
                                self.anchor_replies += 1;
                            }
                            waiting |= queued;
                        }
                    }
                    if !waiting {
                        return self.fallback();
                    }
                }
            }
            Anchor::File {
                digest: expected,
                lines,
            } => {
                let found = self.files.rows.iter().find(|file| {
                    let current = self
                        .file_digests
                        .entry(file.path.clone())
                        .or_insert_with(|| digest(&file.path).unwrap_or_default());
                    *current == expected
                });
                if let Some(file) = found {
                    let path = file.path.clone();
                    let selection = FileFocus {
                        path: path.clone(),
                        lines,
                    };
                    if let Some(lines) = lines {
                        if let Some(patch) =
                            self.patches.iter().find(|patch| patch.filename == path)
                        {
                            if !patch
                                .patch
                                .as_ref()
                                .is_some_and(|patch| contains_lines(patch, lines))
                            {
                                return self.fallback();
                            }
                        } else {
                            self.selected = Some(FileFocus {
                                path: path.clone(),
                                lines: None,
                            });
                            self.collapsed.remove(&path);
                            self.load_selected_patch();
                            if self.loading(&Resource::Patch) || self.files.refresh.is_some() {
                                return None;
                            }
                            return self.fallback();
                        }
                    }
                    self.collapsed.remove(&path);
                    self.expanded.insert(path);
                    self.selected = Some(selection);
                    self.navigation += 1;
                    self.pending = None;
                    self.load_selected_patch();
                } else {
                    if !self.errors.contains_key(&Resource::Files) {
                        self.next(Resource::Files);
                    }
                    if !self.loading(&Resource::Files) {
                        return self.fallback();
                    }
                }
            }
        }
        None
    }

    pub(super) fn fallback(&mut self) -> Option<String> {
        self.pending.take()?;
        Some(self.link.original.clone())
    }
}

fn matches_comment(url: &str, link: &Link, anchor: &str) -> bool {
    Link::parse(url).is_some_and(|candidate| {
        candidate.address == link.address
            && candidate.anchor == Some(Anchor::Comment(anchor.to_owned()))
    })
}

pub(super) fn contains_lines(patch: &str, target: Lines) -> bool {
    patch
        .lines()
        .filter_map(|line| {
            let range = line.strip_prefix("@@ ")?.split_once(" @@")?.0;
            let (left, right) = range.split_once(' ')?;
            let range = if target.left {
                left.strip_prefix('-')?
            } else {
                right.strip_prefix('+')?
            };
            let (start, count) = range.split_once(',').unwrap_or((range, "1"));
            let start = start.parse::<u32>().ok()?;
            let count = count.parse::<u32>().ok()?;
            Some(start..start.checked_add(count)?)
        })
        .any(|range| range.contains(&target.first) && range.contains(&target.last))
}
