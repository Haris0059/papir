use super::{Config, style};

pub fn run(config: Config) -> eframe::Result {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "papir",
        options,
        Box::new(move |cc| {
            style::apply(&cc.egui_ctx, config.theme);
            Ok(Box::new(App))
        }),
    )
}

struct App;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |_| {});
    }
}
