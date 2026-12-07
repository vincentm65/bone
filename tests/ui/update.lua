local catalog, update = require("bone.catalog"), require("bone.update")
local index, http, getenv, notify = catalog.index, bone.http, os.getenv, bone.notify
local said
catalog.index = function(cb) cb({}) end
os.getenv = function() return "npm" end
bone.http = function(_, cb) cb({ status = 200, body = '{ "version": "99.0.0; echo no" }' }) end
bone.notify = function(message) said = message end
update.open()
catalog.index, bone.http, os.getenv, bone.notify = index, http, getenv, notify
eq(said, "No updates: bone and its plugins are up to date", "not a version: not offered")
