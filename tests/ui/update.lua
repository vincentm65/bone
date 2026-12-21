local catalog, update = require("bone.catalog"), require("bone.update")
local index, http, getenv, get = catalog.index, bone.http, os.getenv, bone.settings.get
local latest, installed, kind, source = "99.0.0; echo no", nil, "npm", bone.build.source
catalog.index = function(cb) cb({}) end
os.getenv = function(name)
  if name == "BONE_INSTALL_KIND" then return kind end
  return getenv(name)
end
bone.settings.get = function(path)
  if path == "update.installed" then return installed end
  return get(path)
end
bone.http = function(req, cb)
  if req.url:find("registry.npmjs.org", 1, true) then
    return cb({ status = 200, body = bone.json.encode({ version = latest }) })
  end
  if req.url:find("/releases/latest", 1, true) then
    return cb({ status = 200, body = bone.json.encode({ tag_name = "v" .. latest }) })
  end
  cb({ status = 200, body = bone.json.encode({ commits = {
    { commit = { message = "Faster startup\n\nwhy" } },
    { commit = { message = "A new /update page" } },
  } }) })
end
local function page()
  return update.page({}, { changed = function() end, close = function() end })
end

local p = page()
eq(p.st.step, "none", "not a version: not offered")
eq((update.title(p.st)), "bone is up to date", "up to date title")

latest = "99.0.0"
p = page()
eq(p.st.step, "ready", "a newer version is offered")
eq((update.title(p.st)), "bone 99.0.0 is out", "offer title")
eq(p.st.found.changes[1], "A new /update page", "newest change first, subject only")
eq(p.st.found.changes[2], "Faster startup", "older change next")
local labels = {}
for _, r in ipairs(p.rows()) do labels[#labels + 1] = r.label end
eq(table.concat(labels, ","), "Update now,Skip this version,Not now", "offer actions")

installed = "99.0.0"
p = page()
eq(p.st.step, "none", "installed but not restarted: not offered again")
eq((update.title(p.st)), "Restart to finish", "restart title")
eq(p.rows()[1].label, "Restart now", "restart offered")

kind, installed, latest, bone.build.source = nil, nil, "98.0.0", "/nonexistent/bone"
eq(select(2, update.title({ step = "checking" })), "Looking at GitHub releases and the plugin catalog.", "a release install checks GitHub releases")
p = page()
eq(p.st.step, "ready", "a newer GitHub release is offered")
eq((update.title(p.st)), "bone 98.0.0 is out", "release offer title, v stripped")
eq(p.st.found.changes[1], "A new /update page", "release changes")

catalog.index, bone.http, os.getenv, bone.settings.get, bone.build.source = index, http, getenv, get, source
