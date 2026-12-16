--[[
Controls Jellied Eel from KOReader. Jellied Eel plays in the background, out of sight, and
this talks to it by running its own program with "ctl".
]]
local Device = require("device")
if not Device:isKindle() then
    return { disabled = true }
end

local Dispatcher = require("dispatcher")
local Event = require("ui/event")
local InfoMessage = require("ui/widget/infomessage")
local UIManager = require("ui/uimanager")
local WidgetContainer = require("ui/widget/container/widgetcontainer")
local json = require("json")
local lfs = require("libs/libkoreader-lfs")
local _ = require("gettext")

local PROGRAM = "/var/tmp/jellied-eel/jellied-eel"
local LAUNCHERS = {
    "/mnt/us/jellied-eel/app/launch.sh",
    "/mnt/us/kmc/kpm/packages/jellied-eel/launch.sh",
}

local JelliedEel = WidgetContainer:extend{
    name = "jelliedeel",
    is_doc_only = false,
}

-- The answer to a command, or nil if Jellied Eel isn't running.
local function ctl(command)
    if lfs.attributes(PROGRAM, "mode") ~= "file" then return nil end
    local pipe = io.popen(PROGRAM .. " ctl " .. command .. " 2>/dev/null </dev/null")
    if not pipe then return nil end
    local answer = pipe:read("*a")
    pipe:close()
    answer = answer and answer:gsub("%s+$", "")
    if answer == "" then return nil end
    return answer
end

local function ask(command)
    local answer = ctl(command)
    if not answer then return nil end
    local ok, value = pcall(json.decode, answer)
    if ok and type(value) == "table" then return value end
    return nil
end

-- Plays a book by its id, which becomes part of a command, so it may only be what ids are made of.
local function play(id)
    if type(id) == "string" and id:match("^%x+$") then return ctl("play " .. id) end
end

local function say(text, timeout)
    UIManager:show(InfoMessage:new{ text = text, timeout = timeout or 4 })
end

local function clock(seconds)
    return string.format("%d:%02d", math.floor(seconds / 60), seconds % 60)
end

function JelliedEel:onDispatcherRegisterActions()
    local function add(name, event, title)
        Dispatcher:registerAction("jelliedeel_" .. name, { category = "none", event = event, title = title, general = true })
    end
    add("toggle", "JelliedEelToggle", _("Jellied Eel: play or pause"))
    add("back", "JelliedEelBack", _("Jellied Eel: back 30 seconds"))
    add("on", "JelliedEelOn", _("Jellied Eel: forward 30 seconds"))
    add("open", "JelliedEelOpen", _("Jellied Eel: open"))
end

function JelliedEel:init()
    self:onDispatcherRegisterActions()
    self.ui.menu:registerToMainMenu(self)
    self.footer = function() return self.footer_text end
    self.look_again = function() self:updateFooter() end
end

-- What is playing, in KOReader's own status bar. Asking takes a moment, so it's done now and
-- then, and not at each turn of a page.
function JelliedEel:footerOn()
    return G_reader_settings:nilOrTrue("jelliedeel_footer")
end

function JelliedEel:updateFooter()
    UIManager:unschedule(self.look_again)
    if self.closed then return end
    local footer = self.ui.view and self.ui.view.footer
    if not footer or not footer.addAdditionalFooterContent then return end
    local text
    if self:footerOn() then
        local s = ask("status")
        if s and s.playing and s.title then
            text = "♪ " .. (s.part and s.part ~= "" and s.part or s.title)
            if s.at and s.length then
                text = text .. " −" .. math.ceil((s.length - s.at) / 60) .. "′"
            end
        end
        if s then UIManager:scheduleIn(30, self.look_again) end
    end
    if text and not self.in_footer then
        footer:addAdditionalFooterContent(self.footer)
        self.in_footer = true
    elseif not text and self.in_footer then
        footer:removeAdditionalFooterContent(self.footer)
        self.in_footer = false
    end
    if text ~= self.footer_text then
        self.footer_text = text
        UIManager:broadcastEvent(Event:new("UpdateFooter", true))
    end
end

function JelliedEel:onReaderReady() UIManager:scheduleIn(2, self.look_again) end
function JelliedEel:onResume() UIManager:scheduleIn(2, self.look_again) end
function JelliedEel:onSuspend() UIManager:unschedule(self.look_again) end

function JelliedEel:onCloseWidget()
    self.closed = true
    UIManager:unschedule(self.look_again)
    if self.in_footer then
        self.ui.view.footer:removeAdditionalFooterContent(self.footer)
        self.in_footer = false
    end
end

-- Runs an action once Jellied Eel is running, starting it if need be.
function JelliedEel:whenRunning(action)
    if ask("status") then return action() end
    local launcher
    for _i, path in ipairs(LAUNCHERS) do
        launcher = launcher or (lfs.attributes(path, "mode") == "file" and path)
    end
    if not launcher then
        return say(_("Jellied Eel isn't installed."))
    end
    local wait = InfoMessage:new{ text = _("Starting Jellied Eel…") }
    UIManager:show(wait)
    os.execute("sh " .. launcher .. " background </dev/null >/dev/null 2>&1 &")
    local tries = 0
    local function look()
        tries = tries + 1
        if ask("status") then
            UIManager:close(wait)
            action()
        elseif tries < 30 then
            UIManager:scheduleIn(1, look)
        else
            UIManager:close(wait)
            say(_("Jellied Eel didn't start."))
        end
    end
    UIManager:scheduleIn(1, look)
end

-- Jellied Eel can't show its messages from the background, so they're passed on here. Finding
-- headphones can take it a while.
function JelliedEel:passOnMessages()
    for _i, delay in ipairs({ 2, 8, 16 }) do
        UIManager:scheduleIn(delay, function()
            local status = ask("status")
            if status and status.notice then say(status.notice, 6) end
            self:updateFooter()
        end)
    end
end

function JelliedEel:send(command)
    self:whenRunning(function()
        local answer = ctl(command)
        UIManager:scheduleIn(2, self.look_again)
        if answer == "nothing is playing" then
            local books = ask("books")
            if books and books[1] then
                play(books[1].id)
                self:passOnMessages()
            else
                say(_("Nothing is playing."))
            end
        elseif command == "toggle" then
            self:passOnMessages()
        end
    end)
end

function JelliedEel:onJelliedEelToggle() self:send("toggle") return true end
function JelliedEel:onJelliedEelBack() self:send("back") return true end
function JelliedEel:onJelliedEelOn() self:send("on") return true end

-- KOReader and Jellied Eel can't share the screen, so KOReader closes, and is started again
-- when Jellied Eel is closed.
function JelliedEel:onJelliedEelOpen()
    self:whenRunning(function()
        os.execute(PROGRAM .. " handover </dev/null >/dev/null 2>&1 &")
        UIManager:broadcastEvent(Event:new("Exit"))
    end)
    return true
end

function JelliedEel:playing()
    local s = ask("status")
    if not s then return _("Not running") end
    if not s.title then return _("Nothing is playing") end
    local text = s.title
    if s.part and s.part ~= "" and s.part ~= s.title then text = text .. " · " .. s.part end
    if s.at and s.length then text = text .. "  " .. clock(s.at) .. " / " .. clock(s.length) end
    if not s.playing then text = text .. "  " .. _("(paused)") end
    return text
end

function JelliedEel:books()
    local items = {}
    for _i, book in ipairs(ask("books") or {}) do
        table.insert(items, {
            text = book.by and book.by ~= "" and (book.title .. " · " .. book.by) or book.title,
            callback = function()
                play(book.id)
                self:passOnMessages()
            end,
        })
    end
    if #items == 0 then
        table.insert(items, { text = _("No audiobooks started or kept yet"), enabled = false })
    end
    return items
end

function JelliedEel:addToMainMenu(menu_items)
    local function button(text, command, separator)
        return {
            text = text,
            keep_menu_open = true,
            separator = separator,
            callback = function(menu)
                self:send(command)
                if menu then
                    -- A moment for it to take effect, so that the first line is right.
                    UIManager:scheduleIn(1, function() menu:updateItems() end)
                end
            end,
        }
    end
    menu_items.jelliedeel = {
        text = _("Jellied Eel"),
        sorting_hint = "tools",
        sub_item_table = {
            { text_func = function() return self:playing() end, keep_menu_open = true, separator = true, callback = function(menu) if menu then menu:updateItems() end end },
            button(_("Play or pause"), "toggle"),
            button(_("Back 30 seconds"), "back"),
            button(_("Forward 30 seconds"), "on"),
            button(_("Previous chapter or song"), "previous"),
            button(_("Next chapter or song"), "next"),
            button(_("Louder"), "louder"),
            button(_("Quieter"), "quieter", true),
            {
                text = _("Audiobooks"),
                sub_item_table_func = function()
                    if not ask("status") then
                        return { {
                            text = _("Start Jellied Eel, then open this again"),
                            callback = function() self:whenRunning(function() say(_("Jellied Eel is ready.")) end) end,
                        } }
                    end
                    return self:books()
                end,
            },
            {
                text = _("Show what's playing in the status bar"),
                checked_func = function() return self:footerOn() end,
                callback = function()
                    G_reader_settings:flipNilOrTrue("jelliedeel_footer")
                    self:updateFooter()
                end,
            },
            { text = _("Open Jellied Eel (closes KOReader until you're back)"), callback = function() self:onJelliedEelOpen() end },
        },
    }
end

return JelliedEel
