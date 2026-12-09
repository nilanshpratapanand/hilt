// Hilt cheats for Hollow Knight. Reads <game>/hilt/cheats.ini (written by Hilt and by the
// F-keys here) and reports what really happened to <game>/hilt/cheats_status.json, the same
// contract as Hilt's other cheat scripts. Game members were found by reading the game's own
// Assembly-CSharp.dll; nothing here comes from other trainers.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Text;
using BepInEx;
using HarmonyLib;
using UnityEngine;

namespace Hilt
{
    [BepInPlugin("hilt.cheats.hollowknight", "Hilt cheats", "1.0.3")]
    public class HollowKnightCheats : BaseUnityPlugin
    {
        internal static HollowKnightCheats I;

        // id, hotkey, kind (t = toggle, b = button, n = number), default, min, max, step
        static readonly (string id, KeyCode key, char kind, float def, float min, float max, float step)[] Spec =
        {
            ("god_mode",     KeyCode.F1,  't', 0, 0, 1, 1),
            ("inf_health",   KeyCode.F2,  't', 0, 0, 1, 1),
            ("inf_soul",     KeyCode.F3,  't', 0, 0, 1, 1),
            ("add_geo",      KeyCode.F4,  'b', 0, 0, 1e9f, 1),
            ("inf_dashes",   KeyCode.F5,  't', 0, 0, 1, 1),
            ("inf_jumps",    KeyCode.F6,  't', 0, 0, 1, 1),
            ("charm_slots",  KeyCode.F7,  'n', 0, 0, 40, 1),
            ("one_hit_kill", KeyCode.F8,  't', 0, 0, 1, 1),
            ("damage_mult",  KeyCode.F9,  'n', 1, 1, 10, 1),
            ("run_speed",    KeyCode.F10, 'n', 1, 1, 3, 0.25f),
            ("game_speed",   KeyCode.F11, 'n', 1, 0.25f, 3, 0.25f),
            ("free_notches", KeyCode.F12, 't', 0, 0, 1, 1),
        };

        readonly Dictionary<string, float> cfg = new Dictionary<string, float>();
        readonly Dictionary<string, string> hooks = new Dictionary<string, string>();
        readonly Dictionary<string, long> counters = new Dictionary<string, long>();
        readonly Dictionary<string, string> errors = new Dictionary<string, string>();
        string cfgPath, statusPath;
        DateTime cfgStamp;
        float nextRead, nextStatus;
        float lastGeoButton = -1;
        bool hotkeys = true;
        float? origRun;
        int? origSlots;
        float lastTimeScaleSet = -1;

        void Awake()
        {
            I = this;
            var dir = Path.Combine(Paths.GameRootPath, "hilt");
            Directory.CreateDirectory(dir);
            cfgPath = Path.Combine(dir, "cheats.ini");
            statusPath = Path.Combine(dir, "cheats_status.json");
            foreach (var s in Spec) cfg[s.id] = s.def;
            var h = new Harmony("hilt.cheats.hollowknight");
            Patch(h, typeof(HeroController), "TakeDamage", nameof(Patches.HeroTakeDamage), "hero_damage");
            Patch(h, typeof(HealthManager), "TakeDamage", nameof(Patches.EnemyTakeDamage), "enemy_damage");
            // The game only lets you dash / double jump once you own Mothwing Cloak / Monarch Wings
            // (CanDash reads PlayerData.canDash, CanDoubleJump reads hasDoubleJump). While the cheat
            // is on, the flag is set for the length of that one check and put straight back.
            Patch(h, typeof(HeroController), "CanDash", nameof(Patches.CanDashPre), "dash_check", nameof(Patches.CanDashPost));
            Patch(h, typeof(HeroController), "CanDoubleJump", nameof(Patches.CanJumpPre), "double_jump_check", nameof(Patches.CanJumpPost));
            // Fields used by name: report any a game update renamed, instead of failing silently.
            foreach (var f in new[] { "charmSlots", "charmSlotsFilled", "overcharmed" })
                hooks["field PlayerData." + f] = AccessTools.Field(typeof(PlayerData), f) != null ? "ok" : "missing (game updated?)";
            foreach (var f in new[] { "airDashed", "dashCooldownTimer", "shadowDashTimer", "doubleJumped", "RUN_SPEED" })
                hooks["field " + f] = AccessTools.Field(typeof(HeroController), f) != null ? "ok" : "missing (game updated?)";
            ReadCfg(true);
            lastGeoButton = Val("add_geo");
            Logger.LogInfo("Hilt cheats ready");
        }

        void Patch(Harmony h, Type t, string method, string prefix, string hook, string postfix = null)
        {
            try
            {
                var m = AccessTools.Method(t, method);
                if (m == null) { hooks[hook] = "method not found"; return; }
                h.Patch(m, prefix: new HarmonyMethod(typeof(Patches), prefix),
                    postfix: postfix == null ? null : new HarmonyMethod(typeof(Patches), postfix));
                hooks[hook] = "ok";
            }
            catch (Exception e) { hooks[hook] = e.GetType().Name + ": " + e.Message; }
        }

        internal bool On(string id) => cfg.TryGetValue(id, out var v) && v >= 0.5f;
        internal float Val(string id) => cfg.TryGetValue(id, out var v) ? v : 0;
        internal void Count(string k) { counters.TryGetValue(k, out var n); counters[k] = n + 1; }

        void Update()
        {
            // Separate tries: a failing hotkey read must never stop the cheats themselves.
            try { if (Time.unscaledTime >= nextRead) { nextRead = Time.unscaledTime + 0.25f; ReadCfg(false); } }
            catch (Exception e) { errors["settings"] = e.GetType().Name + ": " + e.Message; }
            try { Apply(); errors.Remove("cheats"); }
            catch (Exception e) { errors["cheats"] = e.GetType().Name + ": " + e.Message; }
            try { Keys(); }
            catch (Exception e) { errors["hotkeys"] = e.GetType().Name + ": " + e.Message; }
            if (Time.unscaledTime >= nextStatus) { nextStatus = Time.unscaledTime + 1f; WriteStatus(); }
        }

        void Keys()
        {
            bool ctrl = Input.GetKey(KeyCode.LeftControl) || Input.GetKey(KeyCode.RightControl);
            bool shift = Input.GetKey(KeyCode.LeftShift) || Input.GetKey(KeyCode.RightShift);
            if (ctrl && shift && Input.GetKeyDown(KeyCode.Home)) { hotkeys = !hotkeys; WriteCfg(); }
            if (!hotkeys) return;
            foreach (var s in Spec)
            {
                if (!Input.GetKeyDown(s.key)) continue;
                var v = cfg[s.id];
                if (s.kind == 't') v = v >= 0.5f ? 0 : 1;
                else if (s.kind == 'b') v += 1;
                else v = Mathf.Clamp(v + (shift ? -s.step : s.step), s.min, s.max);
                cfg[s.id] = v;
                WriteCfg();
            }
        }

        void Apply()
        {
            var hc = HeroController.SilentInstance;
            var pd = PlayerData.instance;
            if (hc == null || pd == null) return;

            if (On("inf_health") && pd.health < pd.maxHealth) { hc.AddHealth(pd.maxHealth - pd.health); Count("health_refills"); }
            if (On("inf_soul") && pd.MPCharge < pd.maxMP) { hc.AddMPCharge(pd.maxMP - pd.MPCharge); Count("soul_refills"); }

            var geo = Val("add_geo");
            if (lastGeoButton >= 0 && geo > lastGeoButton) { hc.AddGeo(1000 * (int)(geo - lastGeoButton)); Count("geo_added"); }
            lastGeoButton = geo;

            if (On("inf_dashes"))
            {
                var t = Traverse.Create(hc);
                t.Field("airDashed").SetValue(false);
                t.Field("dashCooldownTimer").SetValue(0f);
                t.Field("shadowDashTimer").SetValue(0f);
            }
            if (On("inf_jumps")) Traverse.Create(hc).Field("doubleJumped").SetValue(false);

            // Charm notches: the stepper sets the count (0 keeps yours). "Unlimited" keeps at least
            // one notch free after whatever is equipped, so you are never overcharmed. Your own
            // count is put back when both are off.
            var slots = (int)Val("charm_slots");
            var free = On("free_notches");
            if (slots >= 1 || free)
            {
                if (origSlots == null) origSlots = pd.charmSlots;
                var want = slots >= 1 ? slots : pd.charmSlots;
                if (free) want = Math.Max(want, pd.charmSlotsFilled + 1);
                if (pd.charmSlots != want) pd.charmSlots = want;
                if (free && pd.overcharmed) pd.overcharmed = false;
            }
            else if (origSlots != null) { pd.charmSlots = origSlots.Value; origSlots = null; }

            var run = Val("run_speed");
            var runField = Traverse.Create(hc).Field("RUN_SPEED");
            if (Math.Abs(run - 1) > 0.001f)
            {
                if (origRun == null) origRun = runField.GetValue<float>();
                runField.SetValue(origRun.Value * run);
            }
            else if (origRun != null) { runField.SetValue(origRun.Value); origRun = null; }

            // Game speed: leave pauses and the game's own hit-freezes alone.
            var speed = Val("game_speed");
            if (Math.Abs(speed - 1) > 0.001f)
            {
                var ts = Time.timeScale;
                if (ts > 0.05f && (Math.Abs(ts - 1f) < 0.001f || Math.Abs(ts - lastTimeScaleSet) < 0.001f))
                { Time.timeScale = speed; lastTimeScaleSet = speed; }
            }
            else if (lastTimeScaleSet > 0)
            {
                if (Math.Abs(Time.timeScale - lastTimeScaleSet) < 0.001f) Time.timeScale = 1f;
                lastTimeScaleSet = -1;
            }
        }

        void ReadCfg(bool force)
        {
            if (!File.Exists(cfgPath)) return;
            var stamp = File.GetLastWriteTimeUtc(cfgPath);
            if (!force && stamp == cfgStamp) return;
            cfgStamp = stamp;
            string[] lines;
            try { lines = File.ReadAllLines(cfgPath); } catch (IOException) { return; }
            foreach (var line in lines)
            {
                var t = line.Trim();
                if (t.Length == 0 || t[0] == '#') continue;
                var eq = t.IndexOf('=');
                if (eq < 1) continue;
                var k = t.Substring(0, eq).Trim();
                if (!float.TryParse(t.Substring(eq + 1).Trim(), NumberStyles.Float, CultureInfo.InvariantCulture, out var v)) continue;
                if (k == "hotkeys") hotkeys = v >= 0.5f;
                else if (cfg.ContainsKey(k)) cfg[k] = v;
            }
        }

        void WriteCfg()
        {
            var sb = new StringBuilder("# Hilt cheats. Written by Hilt and by in-game hotkeys.\n# Switches: 1 = on, 0 = off. Numbers and sliders: the value. Buttons: a counter.\n");
            foreach (var s in Spec) sb.Append(s.id).Append('=').Append(cfg[s.id].ToString(CultureInfo.InvariantCulture)).Append('\n');
            sb.Append("hotkeys=").Append(hotkeys ? "1" : "0").Append('\n');
            Replace(cfgPath, sb.ToString());
            cfgStamp = File.GetLastWriteTimeUtc(cfgPath);
        }

        static void Replace(string path, string text)
        {
            var tmp = path + ".tmp";
            File.WriteAllText(tmp, text);
            if (File.Exists(path)) File.Replace(tmp, path, null);
            else File.Move(tmp, path);
        }

        static string J(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";

        static void Obj<T>(StringBuilder sb, string name, Dictionary<string, T> d, bool quote)
        {
            sb.Append(',').Append(J(name)).Append(":{");
            var first = true;
            foreach (var kv in d)
            {
                if (!first) sb.Append(',');
                first = false;
                sb.Append(J(kv.Key)).Append(':').Append(quote ? J(kv.Value.ToString()) : kv.Value.ToString());
            }
            sb.Append('}');
        }

        void WriteStatus()
        {
            try
            {
                var pd = PlayerData.instance;
                var inGame = HeroController.SilentInstance != null && pd != null;
                // Raw JSON values: gauges are [current, max], the rest plain numbers.
                var values = new Dictionary<string, string>();
                if (inGame)
                {
                    values["hp"] = "[" + pd.health + "," + pd.maxHealth + "]";
                    values["soul"] = "[" + pd.MPCharge + "," + pd.maxMP + "]";
                    values["geo"] = pd.geo.ToString(CultureInfo.InvariantCulture);
                    values["charm_slots"] = pd.charmSlots.ToString(CultureInfo.InvariantCulture);
                }
                var sb = new StringBuilder("{\"in_game\":").Append(inGame ? "true" : "false");
                Obj(sb, "hooks", hooks, true);
                Obj(sb, "counters", counters, false);
                Obj(sb, "values", values, false);
                Obj(sb, "errors", errors, true);
                sb.Append('}');
                Replace(statusPath, sb.ToString());
            }
            catch { }
        }
    }

    static class Patches
    {
        // Return false = skip the game's method.
        public static bool HeroTakeDamage()
        {
            var c = HollowKnightCheats.I;
            if (c != null && c.On("god_mode")) { c.Count("hits_blocked"); return false; }
            return true;
        }

        // The PlayerData the hero itself checks (HeroController.playerData).
        static readonly AccessTools.FieldRef<HeroController, PlayerData> HeroData =
            AccessTools.FieldRefAccess<HeroController, PlayerData>("playerData");

        // __state carries the real flag from prefix to postfix; the postfix always puts it back,
        // so the save never sees the borrowed ability.
        public static void CanDashPre(HeroController __instance, out bool __state)
        {
            var pd = HeroData(__instance);
            __state = pd != null && pd.canDash;
            var c = HollowKnightCheats.I;
            if (pd != null && !__state && c != null && c.On("inf_dashes")) pd.canDash = true;
        }

        public static void CanDashPost(HeroController __instance, bool __state, bool __result)
        {
            var pd = HeroData(__instance);
            if (pd == null) return;
            if (!__state && pd.canDash && __result) HollowKnightCheats.I?.Count("dashes_given");
            pd.canDash = __state;
        }

        public static void CanJumpPre(HeroController __instance, out bool __state)
        {
            var pd = HeroData(__instance);
            __state = pd != null && pd.hasDoubleJump;
            var c = HollowKnightCheats.I;
            if (pd != null && !__state && c != null && c.On("inf_jumps")) pd.hasDoubleJump = true;
        }

        public static void CanJumpPost(HeroController __instance, bool __state, bool __result)
        {
            var pd = HeroData(__instance);
            if (pd == null) return;
            if (!__state && pd.hasDoubleJump && __result) HollowKnightCheats.I?.Count("double_jumps_given");
            pd.hasDoubleJump = __state;
        }

        public static void EnemyTakeDamage(ref HitInstance hitInstance)
        {
            var c = HollowKnightCheats.I;
            if (c == null) return;
            if (c.On("one_hit_kill")) { hitInstance.DamageDealt = 9999; c.Count("one_hit_kills"); return; }
            var m = c.Val("damage_mult");
            if (m > 1.001f) { hitInstance.DamageDealt = (int)Math.Ceiling(hitInstance.DamageDealt * m); c.Count("damage_multiplied"); }
        }
    }
}
