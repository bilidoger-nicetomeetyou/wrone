//! DBusMenu model and action contract for the tray (W-017).
//!
//! Menu clicks are translated here into versioned IPC requests. Settings and
//! Quit stay local to the tray process; everything else goes through the
//! daemon socket.

use std::collections::HashMap;

use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use wrone_foundation::ipc::{DictationMode, Request, SpeakSource};
use zbus::zvariant::{StructureBuilder, Type, Value};

pub const MENU_PATH: &str = "/MenuBar";
pub const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
pub const ROOT_ID: i32 = 0;
pub const SEPARATOR_ID: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    StartDictation,
    StopDictation,
    SpeakSelection,
    StopSpeaking,
    Settings,
    Quit,
}

impl MenuAction {
    pub const ALL: [Self; 6] = [
        Self::StartDictation,
        Self::StopDictation,
        Self::SpeakSelection,
        Self::StopSpeaking,
        Self::Settings,
        Self::Quit,
    ];

    pub fn id(self) -> i32 {
        match self {
            Self::StartDictation => 1,
            Self::StopDictation => 2,
            Self::SpeakSelection => 3,
            Self::StopSpeaking => 4,
            Self::Settings => 6,
            Self::Quit => 7,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(Self::StartDictation),
            2 => Some(Self::StopDictation),
            3 => Some(Self::SpeakSelection),
            4 => Some(Self::StopSpeaking),
            6 => Some(Self::Settings),
            7 => Some(Self::Quit),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StartDictation => "Start dictation",
            Self::StopDictation => "Stop dictation",
            Self::SpeakSelection => "Read selection aloud",
            Self::StopSpeaking => "Stop speaking",
            Self::Settings => "Settings",
            Self::Quit => "Quit tray",
        }
    }

    /// The daemon request for this menu item. Local actions return `None`.
    pub fn request(self) -> Option<Request> {
        match self {
            Self::StartDictation => Some(Request::StartDictation {
                mode: DictationMode::Toggle,
            }),
            Self::StopDictation => Some(Request::StopDictation),
            Self::SpeakSelection => Some(Request::Speak {
                text: None,
                source: SpeakSource::Selection,
            }),
            Self::StopSpeaking => Some(Request::StopSpeaking),
            Self::Settings | Self::Quit => None,
        }
    }
}

fn property(name: &str, value: Value<'static>) -> (String, Value<'static>) {
    (name.to_string(), value)
}

fn properties(
    pairs: impl IntoIterator<Item = (&'static str, Value<'static>)>,
) -> HashMap<String, Value<'static>> {
    pairs
        .into_iter()
        .map(|(name, value)| property(name, value))
        .collect()
}

#[derive(Debug, Serialize, Type)]
pub struct LayoutNode {
    pub id: i32,
    pub properties: HashMap<String, Value<'static>>,
    pub children: Vec<Value<'static>>,
}

impl LayoutNode {
    fn root(children: Vec<Value<'static>>) -> Self {
        Self {
            id: ROOT_ID,
            properties: properties([("children-display", Value::from("submenu"))]),
            children,
        }
    }

    fn action(action: MenuAction) -> Self {
        Self {
            id: action.id(),
            properties: properties([
                ("label", Value::from(action.label())),
                ("enabled", Value::from(true)),
                ("visible", Value::from(true)),
            ]),
            children: Vec::new(),
        }
    }

    fn separator() -> Self {
        Self {
            id: SEPARATOR_ID,
            properties: properties([
                ("type", Value::from("separator")),
                ("visible", Value::from(true)),
            ]),
            children: Vec::new(),
        }
    }

    fn into_value(self) -> Value<'static> {
        let structure = StructureBuilder::new()
            .add_field(self.id)
            .add_field(self.properties)
            .add_field(self.children)
            .build()
            .expect("menu layout nodes are never empty");
        Value::Structure(structure)
    }
}

/// Build the static menu tree. The daemon state does not remove entries, so
/// clients never see a menu item disappear while the pointer is over it.
pub fn layout() -> LayoutNode {
    let children = vec![
        LayoutNode::action(MenuAction::StartDictation).into_value(),
        LayoutNode::action(MenuAction::StopDictation).into_value(),
        LayoutNode::action(MenuAction::SpeakSelection).into_value(),
        LayoutNode::action(MenuAction::StopSpeaking).into_value(),
        LayoutNode::separator().into_value(),
        LayoutNode::action(MenuAction::Settings).into_value(),
        LayoutNode::action(MenuAction::Quit).into_value(),
    ];
    LayoutNode::root(children)
}

pub fn action_for_event(id: i32, event_id: &str) -> Option<MenuAction> {
    if event_id != "clicked" {
        return None;
    }
    MenuAction::from_id(id)
}

fn properties_for(id: i32) -> Option<HashMap<String, Value<'static>>> {
    if id == ROOT_ID {
        return Some(properties([("children-display", Value::from("submenu"))]));
    }
    if id == SEPARATOR_ID {
        return Some(properties([
            ("type", Value::from("separator")),
            ("visible", Value::from(true)),
        ]));
    }
    MenuAction::from_id(id).map(|action| {
        properties([
            ("label", Value::from(action.label())),
            ("enabled", Value::from(true)),
            ("visible", Value::from(true)),
        ])
    })
}

/// `com.canonical.dbusmenu` object exported at [`MENU_PATH`].
pub struct DbusMenu {
    actions: UnboundedSender<MenuAction>,
}

impl DbusMenu {
    pub fn new(actions: UnboundedSender<MenuAction>) -> Self {
        Self { actions }
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(name = "GetLayout")]
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> (u32, LayoutNode) {
        if parent_id != ROOT_ID {
            return (
                1,
                LayoutNode {
                    id: parent_id,
                    properties: HashMap::new(),
                    children: Vec::new(),
                },
            );
        }
        let mut root = layout();
        if recursion_depth == 0 {
            root.children.clear();
        }
        (1, root)
    }

    #[zbus(name = "GetGroupProperties")]
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, Value<'static>>)> {
        ids.into_iter()
            .filter_map(|id| properties_for(id).map(|props| (id, props)))
            .collect()
    }

    #[zbus(name = "GetProperty")]
    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<Value<'static>> {
        properties_for(id)
            .and_then(|props| props.get(&name).cloned())
            .ok_or_else(|| zbus::fdo::Error::UnknownProperty(format!("menu property {name:?}")))
    }

    #[zbus(name = "Event")]
    fn event(&self, id: i32, event_id: String, _data: Value<'_>, _timestamp: u32) {
        if let Some(action) = action_for_event(id, &event_id) {
            let _ = self.actions.send(action);
        }
    }

    #[zbus(name = "EventGroup")]
    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
        let mut errors = Vec::new();
        for (id, event_id, _data, _timestamp) in events {
            match action_for_event(id, &event_id) {
                Some(action) => {
                    let _ = self.actions.send(action);
                }
                None if MenuAction::from_id(id).is_some() => errors.push(id),
                None => {}
            }
        }
        errors
    }

    #[zbus(name = "AboutToShow")]
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(name = "AboutToShowGroup")]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_actions_have_unique_ids_and_labels() {
        let ids: std::collections::HashSet<i32> =
            MenuAction::ALL.iter().map(|action| action.id()).collect();
        assert_eq!(ids.len(), MenuAction::ALL.len());
        let labels: std::collections::HashSet<&str> = MenuAction::ALL
            .iter()
            .map(|action| action.label())
            .collect();
        assert_eq!(labels.len(), MenuAction::ALL.len());
        for action in MenuAction::ALL {
            assert_eq!(MenuAction::from_id(action.id()), Some(action));
        }
        assert_eq!(MenuAction::from_id(SEPARATOR_ID), None);
    }

    #[test]
    fn menu_items_trigger_the_expected_ipc_requests() {
        assert_eq!(
            MenuAction::StartDictation.request(),
            Some(Request::StartDictation {
                mode: DictationMode::Toggle
            })
        );
        assert_eq!(
            MenuAction::StopDictation.request(),
            Some(Request::StopDictation)
        );
        assert_eq!(
            MenuAction::SpeakSelection.request(),
            Some(Request::Speak {
                text: None,
                source: SpeakSource::Selection
            })
        );
        assert_eq!(
            MenuAction::StopSpeaking.request(),
            Some(Request::StopSpeaking)
        );
        assert_eq!(MenuAction::Settings.request(), None);
        assert_eq!(MenuAction::Quit.request(), None);
    }

    #[test]
    fn only_click_events_dispatch_actions() {
        assert_eq!(
            action_for_event(MenuAction::StartDictation.id(), "clicked"),
            Some(MenuAction::StartDictation)
        );
        assert_eq!(
            action_for_event(MenuAction::StartDictation.id(), "hovered"),
            None
        );
        assert_eq!(action_for_event(999, "clicked"), None);
    }

    #[test]
    fn layout_contains_all_actions_and_a_separator() {
        let (revision, root) = DbusMenu::new(tokio::sync::mpsc::unbounded_channel().0).get_layout(
            ROOT_ID,
            -1,
            Vec::new(),
        );
        assert_eq!(revision, 1);
        assert_eq!(root.id, ROOT_ID);
        assert_eq!(root.children.len(), 7);
        assert_eq!(
            root.properties.get("children-display"),
            Some(&Value::from("submenu"))
        );

        let (_, shallow) = DbusMenu::new(tokio::sync::mpsc::unbounded_channel().0).get_layout(
            ROOT_ID,
            0,
            Vec::new(),
        );
        assert!(shallow.children.is_empty());
    }

    #[test]
    fn properties_and_events_are_exposed_for_known_items() {
        let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
        let menu = DbusMenu::new(actions);
        let props = menu.get_group_properties(vec![ROOT_ID, 1, SEPARATOR_ID, 999], Vec::new());
        assert_eq!(props.len(), 3);
        assert_eq!(props[0].0, ROOT_ID);
        assert_eq!(props[1].0, 1);
        assert_eq!(props[2].0, SEPARATOR_ID);

        menu.event(1, "clicked".into(), Value::from(0i32), 0);
        assert_eq!(received.try_recv().unwrap(), MenuAction::StartDictation);
        menu.event(1, "hovered".into(), Value::from(0i32), 0);
        assert!(received.try_recv().is_err());
        assert!(menu.get_property(1, "label".into()).is_ok());
        assert!(menu.get_property(1, "missing".into()).is_err());
    }
}
