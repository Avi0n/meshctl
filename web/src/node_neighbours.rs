// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A MeshCore repeater's neighbours, administered over the mesh by its
//! console: whom it hears straight, at what SNR and how long ago, to have
//! it forget one, or every one (`neighbor.remove`). Read as the node's
//! page asks it, and read again after each change.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{
    ErrorCode, HeardNeighbor, NewRequest, Request, RequestId, RequestKind, RequestStatus,
};
use std::collections::BTreeMap;

const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");

/// The key a change of every one goes by.
const ALL: u32 = 0;

#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Sending,
    Done,
    Failed(Failure),
}

/// The repeater's neighbours, as its admin forgets them.
#[component]
pub fn NeighboursPanel() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let node = crate::settings::node_of().unwrap_or_default();
    let outcomes = RwSignal::new(BTreeMap::<u32, Outcome>::new());
    let busy = move || outcomes.with(|o| o.values().any(|o| *o == Outcome::Sending));
    // The request they were last read by, and what kept it from being
    // asked: what was read before may be so no longer.
    let since = RwSignal::new(None::<RequestId>);
    let problem = RwSignal::new(None::<Failure>);
    let ours = move |r: &&Request| r.node == node && r.kind == RequestKind::Neighbors;
    let latest = Memo::new(move |_| {
        let since = since.get()?;
        live.requests.with(|requests| {
            requests
                .iter()
                .filter(ours)
                .filter(|r| r.id >= since)
                .max_by_key(|r| r.id)
                .cloned()
        })
    });
    let reading = move || {
        problem.with(Option::is_none)
            && latest.with(|l| {
                l.as_ref()
                    .is_none_or(|r| r.status == RequestStatus::Pending)
            })
    };
    let heard = Memo::new(move |_| {
        latest.with(|l| match l.as_ref()?.reply.as_ref()? {
            meshctl_api::RequestReply::Neighbors { total, nodes } => Some((*total, nodes.clone())),
            _ => None,
        })
    });
    let read = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        since.set(None);
        problem.set(None);
        spawn_local(async move {
            let new = NewRequest {
                node,
                kind: RequestKind::Neighbors,
                channel: 0,
                seconds: None,
                route: None,
            };
            match daemon::ask(radio, &new).await {
                Ok(request) => {
                    let _ = since.try_set(Some(request.id));
                    live.keep_request(request);
                }
                // Asked already: by that one.
                Err(Failure::Rejected(ErrorCode::TooSoon)) => {
                    let pending = live.requests.with_untracked(|requests| {
                        requests
                            .iter()
                            .filter(ours)
                            .filter(|r| r.status == RequestStatus::Pending)
                            .map(|r| r.id)
                            .max()
                    });
                    match pending {
                        Some(id) => _ = since.try_set(Some(id)),
                        None => _ = problem.try_set(Some(Failure::Rejected(ErrorCode::TooSoon))),
                    }
                }
                Err(failure) => _ = problem.try_set(Some(failure)),
            }
        });
    };
    read();
    // And again as the admin screen's own button asks.
    if let Some(crate::sections::FreshReads(ids)) = use_context() {
        Effect::new(move |_| {
            if ids.with(|ids| ids.contains(crate::sections::NEIGHBOURS)) {
                ids.update(|ids| _ = ids.remove(crate::sections::NEIGHBOURS));
                read();
            }
        });
    }

    // One forgotten, or every one, and them read again once it took it.
    let forget = move |neighbour: Option<u32>| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let key = neighbour.unwrap_or(ALL);
        outcomes.update(|o| _ = o.insert(key, Outcome::Sending));
        spawn_local(async move {
            let outcome = match daemon::forget_neighbours(radio, node, neighbour).await {
                Ok(()) => {
                    read();
                    Outcome::Done
                }
                Err(failure) => Outcome::Failed(failure),
            };
            let _ = outcomes.try_update(|o| _ = o.insert(key, outcome));
        });
    };
    let sure = |asked: String| {
        web_sys::window()
            .and_then(|w| w.confirm_with_message(&asked).ok())
            .unwrap_or(false)
    };
    let outcome_of = move |key: u32| {
        move || {
            outcomes.with(|o| o.get(&key).cloned()).map(|outcome| {
                let (text, class) = match outcome {
                    Outcome::Sending => (t_string!(i18n, remote_nodes_sending).to_owned(), ""),
                    Outcome::Done => (t_string!(i18n, mc_node_action_done).to_owned(), "good"),
                    Outcome::Failed(failure) => (crate::node_admin::failed(i18n, &failure), "bad"),
                };
                view! { <p class=format!("remote-outcome {class}")>{text}</p> }
            })
        }
    };

    let row = move |neighbour: HeardNeighbor| {
        let HeardNeighbor {
            node: num,
            seconds_ago,
            snr,
        } = neighbour;
        let known = live.nodes.with_untracked(|nodes| nodes.contains_key(&num));
        let name = crate::chat::node_name(live, num);
        let ago = t_string!(i18n, node_ago)
            .replace("{ago}", &crate::node::duration(u64::from(seconds_ago)));
        let remove = {
            let name = name.clone();
            move |_| {
                if sure(t_string!(i18n, neighbours_forget_sure).replace("{name}", &name)) {
                    forget(Some(num));
                }
            }
        };
        // On a phone, who and how it is heard one over the other, and a bin
        // beside both.
        view! {
            <li class="remote-node neighbour-row">
                <div class="acl-who">
                    <button
                        type="button"
                        class="link name"
                        disabled=!known
                        on:click=move |_| live.open_node(num)
                    >
                        {name}
                    </button>
                    <span class="id">{format!("{num:08x}")}</span>
                </div>
                <span class="neighbour-heard dim">
                    {crate::node::snr_view(snr)}
                    {format!(" · {ago}")}
                </span>
                <button
                    type="button"
                    class="danger-outline neighbour-forget"
                    title=move || t_string!(i18n, neighbours_forget)
                    aria-label=move || t_string!(i18n, neighbours_forget)
                    disabled=busy
                    on:click=remove
                >
                    <span class="icon" inner_html=TRASH></span>
                    <span class="label">{t!(i18n, neighbours_forget)}</span>
                </button>
                {outcome_of(num)}
            </li>
        }
    };
    let forget_all = move |_| {
        if sure(t_string!(i18n, neighbours_forget_all_sure).to_owned()) {
            forget(None);
        }
    };

    view! {
        <div class="section-head">
            <h2>{t!(i18n, remote_neighbors)}</h2>
        </div>
        <div class="remote-nodes">
            <p class="dim remote-intro">{t!(i18n, neighbours_intro)}</p>
            {move || {
                if let Some(failure) = problem.get() {
                    let text = crate::node_admin::failed(i18n, &failure);
                    return view! { <p class="remote-outcome bad">{text}</p> }.into_any();
                }
                if reading() {
                    return view! { <p class="dim">{t!(i18n, neighbours_reading)}</p> }.into_any();
                }
                match heard.get() {
                    None => view! { <p class="remote-outcome bad">{t!(i18n, admin_no_answer)}</p> }
                        .into_any(),
                    Some((_, nodes)) if nodes.is_empty() => {
                        view! { <p class="dim">{t!(i18n, neighbours_empty)}</p> }.into_any()
                    }
                    Some((total, nodes)) => {
                        let more = (u32::try_from(nodes.len()).unwrap_or(0) < total).then(|| {
                            t_string!(i18n, neighbors_told)
                                .replace("{n}", &nodes.len().to_string())
                                .replace("{total}", &total.to_string())
                        });
                        view! {
                            <ul class="remote-node-list">{nodes.into_iter().map(row).collect_view()}</ul>
                            {more.map(|more| view! { <p class="hint dim">{more}</p> })}
                            <div class="remote-link">
                                <button type="button" class="danger-outline" disabled=busy on:click=forget_all>
                                    {t!(i18n, neighbours_forget_all)}
                                </button>
                            </div>
                        }
                        .into_any()
                    }
                }
            }}
            {outcome_of(ALL)}
        </div>
    }
}
