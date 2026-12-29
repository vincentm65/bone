local top = require("bone.ui.change_count").top
local system, refresh_in, frames = bone.system, bone.ui.refresh_in, 0
bone.system = function(_, _, done) done({ code = 3 }) end
bone.ui.refresh_in = function() frames = frames + 1 end
top({ session = { cwd = "/no-repository" }, width = 40 })
bone.system, bone.ui.refresh_in = system, refresh_in
eq(frames, 0, "a folder outside git schedules no redraws")

local count = require("bone.ui.change_count")
local on, press = bone.on, nil
bone.on = function(name, fn) if name == "mouse" then press = fn end end
count.setup()
bone.on = on
bone.system = function(_, _, done) done({ code = 0, stdout = "2\t1\ta.lua\n" }) end
local config = package.config
package.config = "/"
count.top({ session = { cwd = "/a-repository" }, width = 40 })
bone.system, package.config = system, config
local click = { region = "prompt", row = 1, col = 40, button = "left", action = "down" }
local show, shown = bone.ui.show_changes, 0
bone.ui.show_changes = nil
eq(press(click), nil, "with no view of the changes, a click on the count goes on")
bone.ui.show_changes = function() shown = shown + 1 end
eq(press(click), true, "a click on the count is taken")
eq(shown, 1, "a click on the count opens the view that was set")
bone.ui.show_changes = show
