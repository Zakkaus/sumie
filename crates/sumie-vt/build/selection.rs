use std::{fs, path::Path};

use super::{insert_once, replace_once};

pub(super) fn install(source: &Path) {
    fs::write(
        source.join("src/sumie_selection.zig"),
        include_str!("../src/selection.zig"),
    )
    .expect("write Zig selection bridge");
    insert_once(
        &source.join("src/lib_vt.zig"),
        "comptime { @import(\"sumie_search.zig\").install(); }\n",
        "comptime { @import(\"sumie_selection.zig\").install(); }\n",
    );
    let build = source.join("src/build/GhosttyZig.zig");
    insert_once(
        &build,
        "    vt_options.c_abi = true;\n",
        "    vt_options.oniguruma = true;\n",
    );
    insert_once(
        &build,
        "    vt.addImport(\"uucode\", deps.uucode_mod);\n",
        r#"
    if (vt_options.oniguruma) {
        if (b.lazyDependency("oniguruma", .{ .target = cfg.target, .optimize = cfg.optimize })) |dep| {
            vt.addImport("oniguruma", dep.module("oniguruma"));
            if (simd_libs) |libs| try libs.append(b.allocator, dep.artifact("oniguruma").getEmittedBin());
        }
    }
"#,
    );

    // Each rectangle row has two pins on one page. Their relative coordinates
    // already determine the order without traversing the scrollback from its head.
    replace_once(
        &source.join("src/terminal/Selection.zig"),
        &[(
            r"    const start_pt = s.pages.pointFromPin(.screen, self.start()).?.screen;
    const end_pt = s.pages.pointFromPin(.screen, self.end()).?.screen;",
            r"    const start_pin = self.start();
    const end_pin = self.end();
    const start_pt, const end_pt = if (start_pin.node == end_pin.node)
        .{ point.Coordinate{ .x = start_pin.x, .y = start_pin.y },
           point.Coordinate{ .x = end_pin.x, .y = end_pin.y } }
    else
        .{ s.pages.pointFromPin(.screen, start_pin).?.screen,
           s.pages.pointFromPin(.screen, end_pin).?.screen };",
        )],
    );
}
