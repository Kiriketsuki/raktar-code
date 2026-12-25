//! Notice layer of the main window of spec 08 B49 and B50.

use gpui::prelude::*;
use gpui::{App, Context, Div, Entity, Stateful, Subscription, Window, div, px};

use crate::main_window::MainWindow;
use crate::notice_view::{NoticeActionActivated, NoticeDismissed, NoticeHost};
use crate::notices::Notice;

enum NoticeLayerOp {
    Push(Notice),
    Remove(String),
}

pub struct NoticeLayer {
    host: Option<Entity<NoticeHost>>,
    pending: Vec<NoticeLayerOp>,
    _subscriptions: Vec<Subscription>,
}

impl NoticeLayer {
    pub(crate) fn new() -> Self {
        Self {
            host: None,
            pending: Vec::new(),
            _subscriptions: Vec::new(),
        }
    }

    pub(crate) fn install(&mut self, window: &mut Window, cx: &mut Context<MainWindow>) {
        let host = cx.new(|cx| NoticeHost::new(window, cx));
        let dismissed = cx.subscribe(&host, |this, _host, event: &NoticeDismissed, cx| {
            this.on_notice_dismissed(event, cx);
        });
        let activated = cx.subscribe_in(
            &host,
            window,
            |this, _host, event: &NoticeActionActivated, window, cx| {
                this.on_notice_action(event, window, cx);
            },
        );
        self.host = Some(host);
        self._subscriptions = vec![dismissed, activated];
    }

    pub(crate) fn push(&mut self, notice: Notice) {
        self.pending.push(NoticeLayerOp::Push(notice));
    }

    pub(crate) fn remove(&mut self, id: impl Into<String>) {
        self.pending.push(NoticeLayerOp::Remove(id.into()));
    }

    pub(crate) fn dismiss(&mut self, id: &str, cx: &mut Context<MainWindow>) {
        self.pending
            .retain(|op| !matches!(op, NoticeLayerOp::Push(notice) if notice.id == id));
        if let Some(host) = self.host.clone() {
            let present = host.read_with(cx, |host, _| {
                host.notices().iter().any(|notice| notice.id == id)
            });
            if present {
                host.update(cx, |host, cx| host.dismiss(id, cx));
            }
        }
    }

    pub(crate) fn ids(&self, cx: &App) -> Vec<String> {
        let Some(host) = &self.host else {
            return Vec::new();
        };
        host.read_with(cx, |host, _| {
            host.notices()
                .iter()
                .map(|notice| notice.id.clone())
                .collect()
        })
    }

    pub(crate) fn texts(&self, cx: &App) -> Vec<String> {
        let Some(host) = &self.host else {
            return Vec::new();
        };
        host.read_with(cx, |host, _| {
            host.notices()
                .iter()
                .map(|notice| notice.text.clone())
                .collect()
        })
    }

    pub(crate) fn kinds(&self, cx: &App) -> Vec<crate::notices::NoticeKind> {
        let Some(host) = &self.host else {
            return Vec::new();
        };
        host.read_with(cx, |host, _| {
            host.notices().iter().map(|notice| notice.kind).collect()
        })
    }

    pub(crate) fn tab_stops(&self, cx: &App) -> Vec<gpui::FocusHandle> {
        let Some(host) = &self.host else {
            return Vec::new();
        };
        host.read_with(cx, |host, _| host.tab_stops())
    }

    pub(crate) fn has_text_focus(&self, window: &Window, cx: &App) -> bool {
        self.host
            .as_ref()
            .is_some_and(|host| host.read_with(cx, |host, _| host.has_text_focus(window)))
    }

    pub(crate) fn with_layer(
        &mut self,
        root: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) -> Stateful<Div> {
        let Some(host) = self.host.clone() else {
            return root;
        };
        let pending = std::mem::take(&mut self.pending);
        for op in pending {
            match op {
                NoticeLayerOp::Push(notice) => {
                    host.update(cx, |host, cx| host.push(notice, window, cx));
                }
                NoticeLayerOp::Remove(id) => {
                    host.update(cx, |host, cx| host.remove(&id, cx));
                }
            }
        }
        root.child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size_full()
                .child(host),
        )
    }
}

impl MainWindow {
    pub fn push_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice_layer.push(notice);
        cx.notify();
    }

    pub fn remove_notice(&mut self, id: impl Into<String>, cx: &mut Context<Self>) {
        self.notice_layer.remove(id);
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, id: &str, cx: &mut Context<Self>) {
        self.notice_layer.dismiss(id, cx);
        cx.notify();
    }

    pub fn notice_ids(&self, cx: &App) -> Vec<String> {
        self.notice_layer.ids(cx)
    }

    pub fn notice_texts(&self, cx: &App) -> Vec<String> {
        self.notice_layer.texts(cx)
    }

    pub fn notice_kinds(&self, cx: &App) -> Vec<crate::notices::NoticeKind> {
        self.notice_layer.kinds(cx)
    }
}
