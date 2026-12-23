//! Notice layer of the main window of spec 08 B49 and B50.

use gpui::prelude::*;
use gpui::{Context, Div, Entity, Stateful, Window, div, px};

use crate::main_window::MainWindow;
use crate::notice_view::NoticeHost;
use crate::notices::Notice;

pub struct NoticeLayer {
    host: Option<Entity<NoticeHost>>,
    pending: Vec<Notice>,
}

impl NoticeLayer {
    pub(crate) fn new() -> Self {
        Self {
            host: None,
            pending: Vec::new(),
        }
    }

    pub(crate) fn install(&mut self, window: &mut Window, cx: &mut Context<MainWindow>) {
        self.host = Some(cx.new(|cx| NoticeHost::new(window, cx)));
    }

    pub(crate) fn push(&mut self, notice: Notice) {
        self.pending.push(notice);
    }

    pub(crate) fn with_layer(
        &mut self,
        mut root: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) -> Stateful<Div> {
        let Some(host) = self.host.clone() else {
            return root;
        };
        let pending = std::mem::take(&mut self.pending);
        for notice in pending {
            host.update(cx, |host, cx| host.push(notice, window, cx));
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
}
