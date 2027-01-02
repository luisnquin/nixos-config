const scenes = @import("tty_scenes");

const State = extern struct { bytes: [64]u8 align(8) };

comptime {
    if (@sizeOf(scenes.Blackwall) > @sizeOf(State) or @alignOf(scenes.Blackwall) > @alignOf(State))
        @compileError("Blackwall outgrew State");
}

export fn blackwall_init(state: *State) void {
    const wall: *scenes.Blackwall = @ptrCast(state);
    wall.* = .{};
}

const Surge = enum(u8) { calm, dark, static };

export fn blackwall_draw(state: *State, frame: u64, cells: [*]scenes.Cell, w: i32, h: i32) Surge {
    const wall: *scenes.Blackwall = @ptrCast(state);
    const screen: scenes.Buffer = .init(cells[0..@intCast(w * h)], w, h);
    const before = wall.glitch.surge;
    screen.clear();
    wall.scene().draw(screen, .{ .frame = frame, .busy = 30 });
    if (before > 0) return .static;
    return if (wall.glitch.surge > 0) .dark else .calm;
}
