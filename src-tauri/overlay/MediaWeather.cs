using System;
using System.Net.Http;
using System.Threading.Tasks;
using System.Globalization;
using System.Collections.Generic;
using Microsoft.Win32;
using Windows.Media.Control;
using Windows.Devices.Geolocation;

internal sealed class MediaWeather : IDisposable
{
    readonly OverlayHost host;
    readonly HttpClient http = new HttpClient { Timeout = TimeSpan.FromSeconds(10) };
    GlobalSystemMediaTransportControlsSessionManager manager;
    GlobalSystemMediaTransportControlsSession session;
    bool initializing, loading, closed;
    DateTime nextWeather, nextMedia;
    int weatherVersion, mediaVersion;
    internal string MediaTitle = "", WeatherText = "Weather…", WeatherDetail = "Weather unavailable";
    internal bool LocationAllowed, MediaPlaying;
    const string LocationKey =
        @"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
    internal MediaWeather(OverlayHost owner)
    {
        host = owner;
        System.Net.ServicePointManager.SecurityProtocol |= System.Net.SecurityProtocolType.Tls12;
        http.DefaultRequestHeaders.UserAgent.ParseAdd("Hilt-Desktop/1.0");
        ReadLocation();
    }
    void ReadLocation()
    {
        using (var key = Registry.CurrentUser.OpenSubKey(LocationKey)) LocationAllowed =
            key != null && (key.GetValue("Value") as string) == "Allow";
    }
    internal void ToggleLocation()
    {
        try
        {
            using (var k = Registry.CurrentUser.OpenSubKey(LocationKey, true))
            {
                if (k == null)
                    throw new InvalidOperationException();
                k.SetValue("Value", LocationAllowed ? "Deny" : "Allow");
            }
            ReadLocation();
            ResetWeather();
            host.RefreshBars();
        }
        catch
        {
            OverlayHost.Open("ms-settings:privacy-location");
        }
    }
    internal void ResetWeather()
    {
        weatherVersion++;
        nextWeather = DateTime.MinValue;
    }
    internal void RetryWeather()
    {
        ResetWeather();
        WeatherDetail = "Updating forecast…";
        if (!loading) Weather();
    }
    internal void Refresh()
    {

        if (host.Pref.Weather && !loading && DateTime.UtcNow >= nextWeather)
            Weather();
    }
    internal void RefreshMedia()
    {
        if (closed || !host.Pref.Media || initializing || DateTime.UtcNow < nextMedia) return;
        nextMedia = DateTime.UtcNow.AddSeconds(1);
        if (manager == null) StartMedia();
        else Bind();
    }
    void OnUi(Action action)
    {
        if (!closed && host.IsHandleCreated)
        {
            try
            {
                host.BeginInvoke(action);
            }
            catch (InvalidOperationException)
            {
            }
        }
    }
    async void StartMedia()
    {
        initializing = true;
        nextMedia = DateTime.UtcNow.AddSeconds(3);
        try
        {
            var m = await GlobalSystemMediaTransportControlsSessionManager.RequestAsync();
            if (closed)
                return;
            manager = m;
            m.CurrentSessionChanged += CurrentChanged;
            m.SessionsChanged += SessionsChanged; // a player opening or closing is seen at once
            Bind();
        }
        catch
        {
        }
        finally
        {
            initializing = false;
        }
    }
    void CurrentChanged(GlobalSystemMediaTransportControlsSessionManager m, CurrentSessionChangedEventArgs e)
    {
        OnUi(Bind);
    }
    void SessionsChanged(GlobalSystemMediaTransportControlsSessionManager m, SessionsChangedEventArgs e)
    {
        OnUi(Bind);
    }
    void Metadata(GlobalSystemMediaTransportControlsSession s, MediaPropertiesChangedEventArgs e)
    {
        OnUi(ReadMedia);
    }
    void PlaybackChanged(GlobalSystemMediaTransportControlsSession s, PlaybackInfoChangedEventArgs e)
    {
        OnUi(ReadMedia);
    }
    void Bind()
    {
        if (closed || manager == null) return;
        GlobalSystemMediaTransportControlsSession selected;
        try
        {
            // Whatever is playing wins. Otherwise keep the one Windows calls current, then any open
            // player, so a paused track still shows and its play button still works.
            selected = manager.GetCurrentSession();
            if (!IsPlaying(selected))
            {
                GlobalSystemMediaTransportControlsSession first = null;
                foreach (var candidate in manager.GetSessions())
                {
                    if (first == null) first = candidate;
                    if (IsPlaying(candidate)) { selected = candidate; break; }
                }
                if (selected == null) selected = first;
            }
        }
        catch (System.Exception) { return; }
        if (selected != session)
        {
            if (session != null)
            {
                session.MediaPropertiesChanged -= Metadata;
                session.PlaybackInfoChanged -= PlaybackChanged;
            }
            session = selected;
            if (session != null)
            {
                session.MediaPropertiesChanged += Metadata;
                session.PlaybackInfoChanged += PlaybackChanged;
            }
        }
        ReadMedia();
    }
    static bool IsPlaying(GlobalSystemMediaTransportControlsSession candidate)
    {
        try
        {
            var info = candidate == null ? null : candidate.GetPlaybackInfo();
            return info != null && info.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing;
        }
        catch (System.Exception) { return false; }
    }
    internal async void ControlMedia(string command)
    {
        if (session == null && manager != null) Bind();
        var current = session;
        if (current == null) return;
        try
        {
            if (command == "previous") await current.TrySkipPreviousAsync();
            else if (command == "next") await current.TrySkipNextAsync();
            else
            {
                // Show the new state straight away; the player's own report follows a moment later.
                bool wasPlaying = MediaPlaying;
                MediaPlaying = !wasPlaying;
                host.RefreshBars();
                // Explicit play or pause works with more players than the toggle does.
                bool done = wasPlaying ? await current.TryPauseAsync() : await current.TryPlayAsync();
                if (!done) await current.TryTogglePlayPauseAsync();
                // Some players (browsers with a stale tab session) say "done" and do nothing. If the state did not change,
                // press the system Play/Pause media key as well.
                await System.Threading.Tasks.Task.Delay(500);
                var after = current.GetPlaybackInfo();
                bool nowPlaying = after != null &&
                    after.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing;
                if (nowPlaying == wasPlaying) OverlayHost.Keys(0xB3);
            }
        }
        catch (System.Exception) {}
        if (!closed) { nextMedia = DateTime.MinValue; Bind(); }
    }
    async void ReadMedia()
    {
        int version = ++mediaVersion;
        var current = session;
        string title = "";
        bool playing = false;
        try
        {
            if (current != null)
            {
                var playback = current.GetPlaybackInfo();
                playing = playback != null &&
                    playback.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing;
                var media = await current.TryGetMediaPropertiesAsync();
                string name = String.IsNullOrWhiteSpace(media.Title) ? "" : media.Title;
                title = String.IsNullOrWhiteSpace(media.Artist) ? name : (name == "" ? media.Artist : name + " · " + media.Artist);
                if (BrowserMedia.IsBrowser(current.SourceAppUserModelId))
                {
                    // The browser's media session can be stale: trust the video that is open and the real audio level.
                    string seen = BrowserMedia.Better(name);
                    if (seen != null && seen.Length > 0) title = seen;
                    if (!playing && Volume.Peak() > 0.015f) playing = true;
                }
            }
        }
        catch
        {
        }
        if (!closed && version == mediaVersion && current == session && (title != MediaTitle || playing != MediaPlaying))
        {
            MediaTitle = title;
            MediaPlaying = playing;
            host.RefreshBars();
        }
    }
    async void Weather()
    {
        loading = true;
        int version = weatherVersion;
        nextWeather = DateTime.UtcNow.AddMinutes(15);
        double lat=0, lon=0; bool approximateNeeded=false;
        var inv = CultureInfo.InvariantCulture;
        try
        {
            ReadLocation();
            if (String.IsNullOrWhiteSpace(host.Pref.WeatherCity))
            {
                try
                {
                    if (!LocationAllowed)
                        throw new InvalidOperationException("Windows location is off.");
                    var geo = new Geolocator { DesiredAccuracy = PositionAccuracy.Default };
                    var pos = await geo.GetGeopositionAsync(TimeSpan.FromHours(1), TimeSpan.FromSeconds(8));
                    lat = pos.Coordinate.Point.Position.Latitude;
                    lon = pos.Coordinate.Point.Position.Longitude;
                }
                catch
                {
                    if (!host.Pref.EstimateWeatherByIP)
                        throw new InvalidOperationException(
                            "Choose a Weather City or allow approximate IP location in widget settings.");
                    approximateNeeded=true;
                }
                if(approximateNeeded) {
                    var approximate = OverlayHost.Json.Deserialize<Dictionary<string, object>>(
                        await http.GetStringAsync("https://ipapi.co/json/"));
                    if (!approximate.ContainsKey("latitude") || !approximate.ContainsKey("longitude"))
                        throw new InvalidOperationException("Approximate location unavailable. Set your weather city.");
                    lat = Convert.ToDouble(approximate["latitude"], inv);
                    lon = Convert.ToDouble(approximate["longitude"], inv);
                }
            }
            else
            {
                var uri = "https://geocoding-api.open-meteo.com/v1/search?count=1&name=" +
                          Uri.EscapeDataString(host.Pref.WeatherCity);
                var data =
                    OverlayHost.Json.Deserialize<Dictionary<string, object>>(await http.GetStringAsync(uri));
                if (!data.ContainsKey("results"))
                    throw new InvalidOperationException("City could not be found.");
                var rows = data["results"] as System.Collections.IList;
                if (rows == null || rows.Count == 0) throw new InvalidOperationException("City could not be found.");
                var row = (Dictionary<string, object>)rows[0];
                lat = Convert.ToDouble(row["latitude"], inv);
                lon = Convert.ToDouble(row["longitude"], inv);
            }
            var url = "https://api.open-meteo.com/v1/forecast?latitude=" + lat.ToString("F2", inv) +
                      "&longitude=" + lon.ToString("F2", inv) +
                      "&current=temperature_2m,weather_code&temperature_unit=" +
                      (host.Pref.Fahrenheit ? "fahrenheit" : "celsius");
            var result =
                OverlayHost.Json.Deserialize<Dictionary<string, object>>(await http.GetStringAsync(url));
            var sample = (Dictionary<string, object>)result["current"];
            double t = Convert.ToDouble(sample["temperature_2m"], inv);
            int code = Convert.ToInt32(sample["weather_code"]);
            if (version != weatherVersion || closed)
                return;
            WeatherText = (code == 0    ? "☀"
                           : code <= 3  ? "☁"
                           : code >= 95 ? "ϟ"
                                        : "☂") +
                          " " + Math.Round(t) + "°" + (host.Pref.Fahrenheit ? "F" : "C");
            WeatherDetail = WeatherText + " · Open-Meteo · " + DateTime.Now.ToShortTimeString();
        }
        catch (Exception ex)
        {
            if (version == weatherVersion && !closed)
            {
                WeatherDetail = ex.Message;
                WeatherText = "Weather";
                nextWeather = DateTime.UtcNow.AddMinutes(2);
            }
        }
        finally
        {
            loading = false;
            if (!closed)
                host.RefreshBars();
        }
    }
    public void Dispose()
    {
        closed = true;
        if (manager != null)
            manager.CurrentSessionChanged -= CurrentChanged;
        if (session != null)
        {
            session.MediaPropertiesChanged -= Metadata;
            session.PlaybackInfoChanged -= PlaybackChanged;
        }
        http.Dispose();
    }
}
