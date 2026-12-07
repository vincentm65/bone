local top = require("bone.ui.change_count").top
local system, refresh_in, frames = bone.system, bone.ui.refresh_in, 0
bone.system = function(_, _, done) done({ code = 3 }) end
bone.ui.refresh_in = function() frames = frames + 1 end
top({ session = { cwd = "/no-repository" }, width = 40 })
bone.system, bone.ui.refresh_in = system, refresh_in
eq(frames, 0, "a folder outside git schedules no redraws")
