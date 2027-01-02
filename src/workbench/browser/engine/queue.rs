use super::{Action, Mutex, VecDeque};

#[derive(Default)]
pub(super) struct Commands(Mutex<VecDeque<(u64, Action)>>);

impl Action {
    fn continuous(&self) -> bool {
        matches!(
            self,
            Self::Resize(_) | Self::Move { .. } | Self::Scroll { .. }
        )
    }
}

impl Commands {
    pub fn push(&self, id: u64, mut action: Action) {
        let mut commands = self.0.lock().unwrap();
        // Keep at most one sample per stream in a burst. A tab change, key,
        // click or command ends the burst, preserving its exact input order.
        if action.continuous() {
            for index in (0..commands.len()).rev() {
                let (tab, previous) = &commands[index];
                if *tab != id || !previous.continuous() {
                    break;
                }
                match (previous, &mut action) {
                    (Action::Move { drag: a, .. }, Action::Move { drag: b, .. })
                        if a.is_some() != b.is_some() =>
                    {
                        break;
                    }
                    (Action::Move { .. }, Action::Move { .. })
                    | (Action::Resize(_), Action::Resize(_)) => (),
                    (Action::Scroll { delta: old, .. }, Action::Scroll { delta, .. }) => {
                        delta[0] += old[0];
                        delta[1] += old[1];
                    }
                    _ => continue,
                }
                commands.remove(index);
                break;
            }
        }
        commands.push_back((id, action));
    }

    pub fn pop(&self) -> Option<(u64, Action)> {
        self.0.lock().unwrap().pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Metrics;
    use super::*;
    use serde_json::json;
    fn resize(size: [u32; 2]) -> Action {
        Action::Resize(Metrics {
            size,
            dpi: 1.,
            mobile: false,
        })
    }

    #[test]
    fn coalesces_motion_without_crossing_clicks_or_tabs() {
        let commands = Commands::default();
        for n in 1..=10_000 {
            commands.push(
                1,
                Action::Move {
                    point: [n as f32, 0.],
                    drag: None,
                },
            );
            commands.push(
                1,
                Action::Scroll {
                    point: [n as f32, 5.],
                    delta: [1., -2.],
                },
            );
            commands.push(1, resize([n, 600]));
        }
        commands.push(1, Action::Mouse(json!({"type":"mousePressed"})));
        commands.push(
            1,
            Action::Move {
                point: [2., 0.],
                drag: Some(1),
            },
        );
        commands.push(1, Action::Mouse(json!({"type":"mouseReleased"})));
        commands.push(1, resize([400, 500]));
        commands.push(2, resize([300, 200]));
        assert!(
            matches!(commands.pop(), Some((1, Action::Move { point, drag: None })) if point[0] == 10_000.)
        );
        assert!(
            matches!(commands.pop(), Some((1, Action::Scroll { point, delta })) if point == [10_000., 5.] && delta == [10_000., -20_000.])
        );
        assert!(matches!(
            commands.pop(),
            Some((
                1,
                Action::Resize(Metrics {
                    size: [10_000, 600],
                    ..
                })
            ))
        ));
        assert!(
            matches!(commands.pop(), Some((1, Action::Mouse(event))) if event["type"] == "mousePressed")
        );
        assert!(matches!(
            commands.pop(),
            Some((1, Action::Move { drag: Some(1), .. }))
        ));
        assert!(
            matches!(commands.pop(), Some((1, Action::Mouse(event))) if event["type"] == "mouseReleased")
        );
        assert!(matches!(
            commands.pop(),
            Some((
                1,
                Action::Resize(Metrics {
                    size: [400, 500],
                    ..
                })
            ))
        ));
        assert!(matches!(
            commands.pop(),
            Some((
                2,
                Action::Resize(Metrics {
                    size: [300, 200],
                    ..
                })
            ))
        ));
        assert!(commands.pop().is_none());
    }
}
