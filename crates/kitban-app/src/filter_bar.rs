use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::{Icon, IconName, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, EventEmitter, SharedString, Subscription, TestSupportExt as _, Window, div, px,
};
use kitban_core::{Facet, FacetOption, Filter, Workspace};

use crate::theme;

/// One line in a facet's list.
#[derive(Clone, PartialEq)]
struct Choice(FacetOption);

impl SearchableListItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.0.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.0.key
    }
}

struct FacetList {
    facet: Facet,
    choices: Vec<Choice>,
    list: Entity<ComboboxState<Vec<Choice>>>,
}

/// The user changed the filter.
pub struct FilterChanged(pub Filter);

/// The lists that narrow down the cards, and the search field.
pub struct FilterBar {
    filter: Filter,
    /// Items the filter lets through, and items in all.
    count: (usize, usize),
    search: Entity<InputState>,
    facets: Vec<FacetList>,
    _events: Vec<Subscription>,
}

impl EventEmitter<FilterChanged> for FilterBar {}

fn title(facet: Facet) -> &'static str {
    match facet {
        Facet::Status => "Status",
        Facet::Assignee => "Assignee",
        Facet::Label => "Label",
        Facet::Kind => "Type",
    }
}

impl FilterBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles"));
        let mut events = vec![cx.subscribe(&search, |this, search, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter.text = search.read(cx).value().to_string();
                this.changed(cx);
            }
        })];
        let facets = Facet::ALL
            .into_iter()
            .map(|facet| {
                let list = cx.new(|cx| {
                    ComboboxState::new(vec![], vec![], window, cx)
                        .multiple(true)
                        .searchable(true)
                });
                events.push(cx.subscribe(
                    &list,
                    move |this, _, event: &ComboboxEvent<Vec<Choice>>, cx| {
                        if let ComboboxEvent::Change(keys) = event {
                            this.filter.choose(facet, keys.clone());
                            this.changed(cx);
                        }
                    },
                ));
                FacetList {
                    facet,
                    choices: vec![],
                    list,
                }
            })
            .collect();
        Self {
            filter: Filter::default(),
            count: (0, 0),
            search,
            facets,
            _events: events,
        }
    }

    fn changed(&self, cx: &mut Context<Self>) {
        cx.emit(FilterChanged(self.filter.clone()));
    }

    /// Follows the projects as they load. Lists that stay the same are left
    /// alone, since the user may have one open.
    pub fn sync(&mut self, workspace: &Workspace, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = workspace.filter.clone();
        self.count = workspace.count();
        for facet in &mut self.facets {
            let options = workspace.options(facet.facet).into_iter();
            let choices: Vec<_> = options.map(Choice).collect();
            if facet.choices != choices {
                facet.choices = choices.clone();
                // Keeps what is chosen, except options that are gone.
                facet
                    .list
                    .update(cx, |list, cx| list.set_items(choices, window, cx));
            }
        }
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        for facet in &self.facets {
            facet
                .list
                .update(cx, |list, cx| list.set_selected_indices([], window, cx));
        }
        self.filter = Filter::default();
        self.changed(cx);
    }

    /// The search field, which the title bar shows.
    pub fn search(&self) -> impl IntoElement + use<> {
        div().id("filter-text").test_support().w_full().child(
            Input::new(&self.search)
                .cleanable(true)
                .bg(theme::CARD)
                .border_color(theme::LINE)
                .prefix(
                    Icon::new(IconName::Search)
                        .small()
                        .text_color(theme::TEXT_MUTED),
                ),
        )
    }

    fn render_facet(&self, facet: &FacetList) -> impl IntoElement + use<> {
        let name = title(facet.facet);
        let label = match self.filter.chosen(facet.facet) {
            [] => name.to_string(),
            [key] => {
                let chosen = facet.choices.iter().find(|choice| choice.0.key == *key);
                format!("{name}: {}", chosen.map_or(key, |choice| &choice.0.name))
            }
            keys => format!("{name}: {}", keys.len()),
        };
        let active = !self.filter.chosen(facet.facet).is_empty();
        let (edge, fill, ink) = if active {
            (theme::TEAL, theme::TEAL_TINT, theme::TEAL_BRIGHT)
        } else {
            (theme::LINE, theme::CARD, theme::TEXT_SOFT)
        };
        div()
            .id(SharedString::from(format!("filter-{name}")))
            .test_support()
            .flex_none()
            .max_w(px(220.))
            .child(
                Combobox::new(&facet.list)
                    .bg(fill)
                    .border_color(edge)
                    .text_color(ink)
                    .menu_width(px(260.))
                    .search_placeholder("Search")
                    .render_trigger(move |_, _, _| {
                        h_flex()
                            .min_w_0()
                            .gap(px(6.))
                            .child(div().min_w_0().truncate().child(label.clone()))
                            .child(Icon::new(IconName::ChevronDown).xsmall())
                    }),
            )
    }
}

impl Render for FilterBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (shown, all) = self.count;
        let filtered = !self.filter.is_empty();
        let cards = if all == 1 { "card" } else { "cards" };
        let count = if filtered {
            format!("{shown} of {all} {cards}")
        } else {
            format!("{all} {cards}")
        };
        h_flex()
            .id("filters")
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .text_sm()
            .children(self.facets.iter().map(|facet| self.render_facet(facet)))
            .when(filtered, |this| {
                this.child(
                    Button::new("clear-filters")
                        .ghost()
                        .font_medium()
                        .text_color(theme::TEAL_BRIGHT)
                        .label("Clear filters")
                        .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .text_size(px(13.))
                    .text_color(theme::TEXT_MUTED)
                    .child(count),
            )
    }
}
