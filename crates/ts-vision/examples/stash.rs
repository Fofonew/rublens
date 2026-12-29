//! Prints what [`ts_vision::stash`] sees on captures of the inventory:
//! `cargo run -p ts-vision --example stash -- CAPTURE.png…`
use ts_platform::Point;
use ts_vision::{Frame, UiTheme, find_item_cells, find_stash, stash, stash_area};

fn main() {
    for file in std::env::args().skip(1) {
        let screen = Frame::load_png(std::path::Path::new(&file), Point::new(0, 0)).expect("image");
        let scale = screen.height as f32 / 1080.0;
        let start = std::time::Instant::now();
        let frame = screen.crop(stash_area(screen.rect(), scale)).expect("area");
        let Some(grid) = find_stash(&frame, scale) else {
            println!("{file}: no stash");
            continue;
        };
        println!("{file}: {grid:?} {:?}", start.elapsed());
        let cells = find_item_cells(&frame, scale, &UiTheme::default());
        println!(
            "{:?}, {} items, {} off the grid",
            start.elapsed(),
            cells.len(),
            cells.iter().filter(|c| grid.place(c.rect).is_none()).count()
        );
        for row in grid.first_row..grid.first_row + grid.rows {
            let line: Vec<String> = (0..stash::COLUMNS)
                .map(|col| {
                    let at = grid.cell(row, col);
                    match cells.iter().find(|c| grid.place(c.rect) == Some((row, col))) {
                        Some(c) => {
                            let tick = if stash::found_in_raid(&frame, c.rect, scale) { "v" } else { "" };
                            let count = stash::stack(&frame, c.rect, scale).map(|n| n.to_string()).unwrap_or_default();
                            format!("{}x{}{tick}{count}", c.cells.0, c.cells.1)
                        }
                        None if stash::is_empty(&frame, at) => "--".into(),
                        None => ".".into(),
                    }
                })
                .collect();
            println!("{row:3} {}", line.iter().map(|c| format!("{c:>9}")).collect::<String>());
        }
    }
}
