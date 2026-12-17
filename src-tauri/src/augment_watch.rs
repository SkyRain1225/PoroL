use crate::skill_overlay::Overlay;

#[tauri::command]
pub fn set_augment_overlay_enabled(enabled: bool, state: tauri::State<'_, Overlay>) {
    state.augment_enabled.send_if_modified(|current| {
        let changed = *current != enabled;
        *current = enabled;
        changed
    });
}

#[cfg(windows)]
pub use worker::start;

#[cfg(windows)]
mod worker {
    use super::Overlay;
    use crate::skill_overlay::Game;
    use augment_overlay::{
        Grade, Label, Matcher, Reader,
        windows::{GameWindow, present},
    };
    use data::opgg::Opgg;
    use lcu::GameKind;
    use std::{sync::Arc, time::Duration};
    use tauri::{AppHandle, Manager};
    use tokio::{
        sync::{oneshot, watch},
        time::sleep,
    };

    pub fn start(app: &AppHandle) {
        let state = app.state::<Overlay>();
        tauri::async_runtime::spawn(run(
            app.clone(),
            state.game.subscribe(),
            state.augment_enabled.subscribe(),
        ));
    }

    async fn run(
        app: AppHandle,
        mut games: watch::Receiver<Option<Arc<Game>>>,
        mut enabled: watch::Receiver<bool>,
    ) {
        loop {
            let Ok(Some(game)) = games.wait_for(Option::is_some).await.map(|g| g.clone()) else {
                return;
            };
            let active = *enabled.borrow_and_update();
            let changed = tokio::select! {
                biased;
                result = games.changed() => result,
                result = enabled.changed() => result,
                () = session(&app, &game), if active => Ok(()),
            };
            display(&app, None, Vec::new()).await;
            if changed.is_err() {
                return;
            }
        }
    }

    async fn session(app: &AppHandle, game: &Game) {
        let mut playing = game.in_progress.subscribe();
        // The champion-select pick is already available during GameStart.
        // Recover a missing pick from the client once the match is in progress.
        if game.pick.is_none() && playing.wait_for(|active| *active).await.is_err() {
            return;
        }
        let champion = loop {
            let pick = match game.pick {
                Some(pick) => Ok((pick.mode == GameKind::Mayhem).then_some(pick.champion_id)),
                None => game.client.in_game_mayhem_champion().await,
            };
            match pick {
                Ok(Some(id)) => break id,
                Ok(None) => return std::future::pending().await,
                Err(_) => sleep(Duration::from_secs(5)).await,
            }
        };
        let matcher = loop {
            if let Ok(augments) = app.state::<Opgg>().mayhem_overlay_tiers(champion).await {
                let rows: Vec<_> = augments
                    .into_iter()
                    .map(|augment| {
                        let grade = Grade {
                            tier: augment.tier,
                            pick_rank: augment.pick_rank,
                            pick_total: augment.pick_total,
                            performance_rank: augment.performance_rank,
                            performance_total: augment.performance_total,
                            best: false,
                        };
                        (augment.name, grade)
                    })
                    .collect();
                if let Ok(Some(matcher)) =
                    tokio::task::spawn_blocking(move || Matcher::new(&rows)).await
                {
                    break Arc::new(matcher);
                }
            }
            sleep(Duration::from_secs(30)).await;
        };
        loop {
            if playing.wait_for(|active| *active).await.is_err() {
                return;
            }
            tokio::select! {
                biased;
                _ = playing.changed() => {}
                () = read_cards(app, &matcher) => return,
            }
            display(app, None, Vec::new()).await;
        }
    }

    async fn read_cards(app: &AppHandle, matcher: &Arc<Matcher>) {
        let mut layouts = None;
        let mut reader = Reader::default();
        let mut visible = false;
        let mut button_misses = 0u32;
        loop {
            let matcher = matcher.clone();
            let result = tokio::task::spawn_blocking(move || {
                let mut window = GameWindow::foreground();
                // The bottom button shows only while cards are open. While idle
                // read just that button and never the cards.
                let mut skip = false;
                let mut button_on = false;
                // Reuse the capture taken while checking for open cards.
                let mut captured = None;
                if let Some(game) = window {
                    match game.card_button(&mut layouts) {
                        Some(true) => {
                            button_misses = 0;
                            button_on = true;
                        }
                        Some(false) => {
                            button_misses += 1;
                            if reader.is_idle() {
                                skip = true;
                            } else if button_misses >= 3 {
                                // A hover description can cover the button while
                                // the cards stay up, so give up only when the
                                // cards are gone too.
                                let read = window.and_then(|game| game.samples(&mut layouts));
                                let still_open = read.as_ref().is_some_and(|cards| !cards.is_empty());
                                captured = Some(read);
                                if !still_open {
                                    reader.clear();
                                    skip = true;
                                }
                            }
                        }
                        None => {}
                    }
                }
                let cards = if skip {
                    window.map(|_| Vec::new())
                } else if let Some(read) = captured {
                    read
                } else {
                    window.and_then(|game| game.samples(&mut layouts))
                };
                let badges = if let Some(cards) = cards {
                    reader.observe_cards(&cards, &matcher)
                } else {
                    // Alt-tab: hide, but keep what was read so the badges
                    // return on the first capture after the game is focused.
                    reader.interrupted();
                    window = None;
                    Vec::new()
                };
                (reader, layouts, window, badges, button_misses, button_on)
            })
            .await;
            let Ok((updated, updated_layouts, window, badges, misses, button_on)) = result else {
                return;
            };
            button_misses = misses;
            reader = updated;
            layouts = updated_layouts;
            // Checking focus is cheap, so look for the return more often.
            let wait = if window.is_some() {
                // Idle checks the button once a second; once it shows, read fast.
                if button_on {
                    reader.interval_ms().min(100)
                } else {
                    reader.interval_ms()
                }
            } else {
                200
            };
            if visible || !badges.is_empty() {
                visible = !badges.is_empty();
                display(app, window, badges).await;
            }
            sleep(Duration::from_millis(wait)).await;
        }
    }

    async fn display(app: &AppHandle, game: Option<GameWindow>, badges: Vec<Label>) {
        let (done, wait) = oneshot::channel();
        if app
            .run_on_main_thread(move || {
                if !done.is_closed() {
                    present(game, &badges);
                }
                let _ = done.send(());
            })
            .is_ok()
        {
            let _ = wait.await;
        }
    }
}
