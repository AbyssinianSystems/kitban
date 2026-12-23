use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, EventEmitter, SharedString, Subscription, TestSupportExt as _, Window,
    div, px,
};
use kitban_core::{Facet, FacetOption, Filter, Workspace};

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

/// The search field and lists that narrow down the cards.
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
        Facet::Project => "Project",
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

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn render_facet(&self, facet: &FacetList, cx: &App) -> impl IntoElement + use<> {
        let name = title(facet.facet);
        let chosen = self.filter.chosen(facet.facet).len();
        let muted = cx.theme().muted_foreground;
        div()
            .id(SharedString::from(format!("filter-{name}")))
            .test_support()
            .flex_none()
            .w(px(128.))
            .child(
                Combobox::new(&facet.list)
                    .small()
                    .menu_width(px(260.))
                    .search_placeholder("Search")
                    .render_trigger(move |_, _, _| {
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(if chosen == 0 {
                                name.to_string()
                            } else {
                                format!("{name}: {chosen}")
                            })
                            .child(Icon::new(IconName::ChevronDown).small().text_color(muted))
                    }),
            )
    }
}

impl Render for FilterBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (shown, all) = self.count;
        h_flex()
            .id("filters")
            .flex_none()
            .flex_wrap()
            .px_4()
            .pb_2()
            .gap_2()
            .child(
                div()
                    .id("filter-text")
                    .test_support()
                    .w(px(220.))
                    .child(Input::new(&self.search).small().cleanable(true)),
            )
            .children(self.facets.iter().map(|facet| self.render_facet(facet, cx)))
            .when(!self.filter.is_empty(), |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{shown} of {all}")),
                )
                .child(
                    Button::new("clear-filters")
                        .ghost()
                        .small()
                        .label("Clear filters")
                        .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
                )
            })
    }
}
