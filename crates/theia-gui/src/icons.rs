//! Lucide icons, drawn white and tinted when painted. egui_extras' SVG
//! loader rasterizes them at the size and scale they are shown at.

use egui::{Color32, ImageSource, Rect, Ui, include_image};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    Previous,
    Next,
    Close,
    SdrPreview,
    Details,
    Copy,
    Library,
    OpenFolder,
    OpenImage,
    Compare,
    Options,
    Candidate,
    LeftOut,
    Swap,
    Add,
    DropDown,
    Grip,
    Divider,
    Folder,
    Home,
    Filter,
    GoToFolder,
    AddFolder,
    Warning,
    Tools,
    Edit,
    OwnWindow,
    Done,
    Failed,
    Bin,
}

impl Icon {
    fn source(self) -> ImageSource<'static> {
        match self {
            Self::Previous => include_image!("../assets/icons/chevron-left.svg"),
            Self::Next => include_image!("../assets/icons/chevron-right.svg"),
            Self::Close => include_image!("../assets/icons/x.svg"),
            Self::SdrPreview => include_image!("../assets/icons/sun-dim.svg"),
            Self::Details => include_image!("../assets/icons/panel-right.svg"),
            Self::Copy => include_image!("../assets/icons/copy.svg"),
            Self::Library => include_image!("../assets/icons/images.svg"),
            Self::OpenFolder => include_image!("../assets/icons/folder-open.svg"),
            Self::OpenImage => include_image!("../assets/icons/image.svg"),
            Self::Compare => include_image!("../assets/icons/columns-2.svg"),
            Self::Options => include_image!("../assets/icons/settings.svg"),
            Self::Candidate => include_image!("../assets/icons/eye.svg"),
            Self::LeftOut => include_image!("../assets/icons/eye-off.svg"),
            Self::Swap => include_image!("../assets/icons/arrow-left-right.svg"),
            Self::Add => include_image!("../assets/icons/plus.svg"),
            Self::DropDown => include_image!("../assets/icons/chevron-down.svg"),
            Self::Grip => include_image!("../assets/icons/grip-vertical.svg"),
            Self::Divider => include_image!("../assets/icons/chevrons-left-right.svg"),
            Self::Folder => include_image!("../assets/icons/folder.svg"),
            Self::Home => include_image!("../assets/icons/house.svg"),
            Self::Filter => include_image!("../assets/icons/funnel.svg"),
            Self::GoToFolder => include_image!("../assets/icons/folder-search.svg"),
            Self::AddFolder => include_image!("../assets/icons/folder-plus.svg"),
            Self::Warning => include_image!("../assets/icons/triangle-alert.svg"),
            Self::Tools => include_image!("../assets/icons/wrench.svg"),
            Self::Edit => include_image!("../assets/icons/pencil.svg"),
            Self::OwnWindow => include_image!("../assets/icons/square-arrow-out-up-right.svg"),
            Self::Done => include_image!("../assets/icons/circle-check.svg"),
            Self::Failed => include_image!("../assets/icons/circle-x.svg"),
            Self::Bin => include_image!("../assets/icons/trash-2.svg"),
        }
    }

    /// Paint the icon into `rect`, tinted.
    pub fn paint(self, ui: &Ui, rect: Rect, tint: Color32) {
        egui::Image::new(self.source())
            .tint(tint)
            .paint_at(ui, rect);
    }
}
