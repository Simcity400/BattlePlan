#[path = "../app-shell/windows_res.rs"]
mod windows_res;

fn main() {
    windows_res::emit("battleplan-cli", "BattlePlan command line", false);
}
