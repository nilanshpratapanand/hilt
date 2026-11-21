/* Hilt stock RPG Maker party tools, format 1.
 * @plugindesc Four offline party controls for Hilt on RPG Maker MV/MZ.
 * @help Use F6 for gold, F7 for recovery, F9 to restock and F10 to level up.
 * Run from the map, outside events and dialogue.
 */
(function () {
    "use strict";
    var actions = [
        { id: "party_gold", key: "F6", run: function () { $gameParty.gainGold(10000); } },
        { id: "party_recover", key: "F7", run: function () { $gameParty.allMembers().forEach(function (a) { a.recoverAll(); }); } },
        { id: "party_restock", key: "F9", run: function () {
            $gameParty.items().forEach(function (item) {
                if (item.itypeId === 1 && item.consumable) $gameParty.gainItem(item,10,false);
            });
        } },
        { id: "party_level", key: "F10", run: function () {
            $gameParty.allMembers().forEach(function (a) { if (!a.isMaxLevel()) a.changeLevel(a.level+1,false); });
        } }
    ];
    function onMap() {
        return SceneManager._scene instanceof Scene_Map && SceneManager._scene.isActive() &&
            $gameParty && !$gameMessage.isBusy() && !$gameMap.isEventRunning();
    }
    var hotkeys = true, previous = null, errors = {};
    function apply(action) {
        try { action.run(); delete errors[action.id]; }
        catch (error) { errors[action.id] = String(error); }
    }
    document.addEventListener("keydown",function (event) {
        if (!hotkeys || event.repeat || event.ctrlKey || event.shiftKey || event.altKey || event.metaKey || !onMap()) return;
        var key = event.key || ("F"+(event.keyCode-111));
        actions.forEach(function (action) {
            if (action.key === key) { event.preventDefault(); apply(action); }
        });
    });
    if (typeof require !== "function" || typeof process === "undefined" || !process.mainModule) return;
    var fs = require("fs"), path = require("path"), base = path.dirname(process.mainModule.filename);
    if (!fs.existsSync(path.join(base,"js","plugins.js"))) base=path.join(base,"www");
    var cfg = path.join(base,"hilt","cheats.ini"), status = path.join(base,"hilt","cheats_status.json");
    var temporary = status+"."+process.pid+".tmp", lastReport = 0;
    function sync() {
        var raw;
        try { raw=fs.readFileSync(cfg,"utf8"); } catch (_) { return; }
        var values={};
        raw.split(/\r?\n/).forEach(function (line) {
            var m=/^([a-z_]+)=(\d+)$/.exec(line);
            if (m) values[m[1]]=Number(m[2]);
        });
        hotkeys=values.hotkeys!==0;
        var active=!!onMap();
        actions.forEach(function (a) {
            var n=values[a.id]||0;
            if (previous && n>previous[a.id] && active) {
                // Preserve distinct presses that landed between polls.
                for (var i=previous[a.id]; i<n && i<previous[a.id]+1000; i++) apply(a);
            }
            values[a.id]=n;
        });
        previous=values;
        if (Date.now()-lastReport>=1000) {
            lastReport=Date.now();
            try {
                fs.writeFileSync(temporary,JSON.stringify({in_game:active,errors:errors}),"utf8");
                fs.renameSync(temporary,status);
            } catch (_) { /* A read-only game folder can still use keyboard controls. */ }
        }
    }
    sync();
    setInterval(sync,250);
}());
