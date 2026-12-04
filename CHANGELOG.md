# Changelog

## Unreleased

## 0.9.3 – 2026-12-04

- **Now's big chart keeps its height.** A chart with a note under it (Fire danger, and the daily figures that stand in for detailed readings) now gives the note's room up from the chart, so the tiles below don't move when a card is picked.
- **No flash on Pressure.** Charts that open on more than a day (Pressure starts at 3 days) showed the daily stand-in for a moment while the detailed readings were being fetched; they now wait for them.
- **The next 48 hours on Forecast has a panel of its own,** with a heading, so it no longer looks lined up with the seven days above.

## 0.9.2 – 2026-12-04

- **The Fire danger chart on Now ran off the right of the window.** Its note about the bands sat on one unwrapped line beside the key; the key now wraps, and a chart's note goes on its own line, wrapped to the panel.

## 0.9.1 – 2026-12-03

- **Indoors on Seasons showed a swing inside of 0°** and an inside of about 5° for stations whose older history had no indoor sensor. MX logs those years as 0° at 0% indoors (here, years brought over from Weather Display), and Isobar took them as readings. Log lines with indoor 0° at 0% now carry no indoor reading; those already stored are cleared once at startup (meta `log_indoor`), and a day whose inside never moves is left out of the analysis.

## 0.9.0 – 2026-12-03

For review before 1.0.

- **Find my station (M1):** Settings → Station → Find my station looks for Cumulus MX on port 8998 at every address on the local /24 network and on this computer (48 at a time, a 400 ms knock, then a real `currentdata` request), and lists each one found with its version and temperature; Use this fills in the address. The first-run welcome mentions it.
- **Across the room (M2):** a view of its own, from the Now header, with the temperature as big as the window allows, feels like, today's high and low, and wind, rain, pressure and humidity tiles, under the clock and date. Scales with the window; Esc or a double-click leaves, F11 fills the screen, and the pointer hides when still. (The owner's reshaping of a text-size setting.)
- **Dates and numbers for other countries (M3):** Settings → Appearance → Dates (day or month first) and Decimal mark (point or comma, with thousands spaced). Everything on screen follows; reports and the CSV keep the decimal point, with their worded dates in the chosen order.
- **Pictures of a chart (M5):** right-click any panel with a chart for Copy picture or Save picture… (PNG, starting in the Reports folder): the panel as it looks, cropped from a screenshot of the window once the menu has gone, without the hover read-out.
- **Fire danger, indicative (N1):** McArthur's FFDI from the station's readings, with Griffiths' drought factor from a Keetch-Byram drought index built from the rain. A Fire danger card on Now (with a detail chart) and a year of it on Seasons, clearly marked as not the official rating.
- **Should I water today? (N2):** on Seasons, Yes, Hold off or No need from a 25 mm soil bucket over the last 30 days and the next two days' forecast rain.
- **Tanks: the week ahead (N3):** the forecast's rain through the tank model, a day at a time: caught, used, overflow and level.
- **Moon and twilight (N4):** a Now card with the moon drawn for the hemisphere, its phase, the next new or full moon, moonrise and moonset, first and last light and the golden hour.
- **The year on one card (N5):** a Reports choice that lays out the year's headline figures and a monthly chart on one card, to copy or save as a picture.
- **How good is the forecast here? (O1):** a year of Open-Meteo's day-before forecasts (historical forecast API) scored against the station: the bias on highs and lows, the typical miss, rain days caught and false alarms, and a monthly bias chart. Correct the week ahead takes each month's bias off the forecast.
- **The long view (O2):** ERA5 from 1940 for the station's spot (Open-Meteo's archive API), adjusted to read like the station, with the trends since 1940 and 1970, the 1991–2020 normals by month beside the station's own, and the station's years drawn on top. Stored in a new `model_days` table, cleared if the location moves.
- **Sensor check (O3):** on Health, the thermometer, rain gauge and anemometer against the model, the last 60 or 90 days against how the two usually compare.
- **Air quality and smoke (O4):** on Forecast, PM2.5 now and at its worst in the next 48 hours with Australian hourly bands, PM10 and tomorrow's UV, from Open-Meteo's air-quality API (CAMS).
- **Start with Windows (Z17):** Settings → Appearance → Start with Windows (Start when I log in on Linux), with a wait of none, 30 seconds, 1, 2 or 5 minutes (1 minute to begin with) so the computer can settle first. An `Isobar` entry in the registry's `Run` key on Windows, an XDG autostart file on Linux, running Isobar with `--start-delay N`; it lives on the computer, not in `settings.json`, so a shared settings folder doesn't spread it. Each start points the entry at the program that's running, so a new version saved elsewhere carries on. A delayed start that finds Isobar already open (opened by hand during the wait) quits quietly; a lock file, `running.lock`, beside `folder.json` tells it.
- **Fold a page's sections away:** clicking the current page's name in the rail now folds its section list (an arrow shows open or folded), and again brings it back; it used to go back to the page's top.
- **Sections in the side rail (Z16):** the page on screen lists its sections under its name, indented in smaller type; click one to jump to it. A violet mark follows the section in view as you scroll (or stays on the one clicked, for a short last section that can't reach the top), and clicking the page's name again goes back to its top. Found from each panel's heading as the page draws, so new panels join the list without anything else to change. The page list scrolls if a long one doesn't fit a small window.


## 0.8.1 – 2026-12-03

- **The window opens where you left it (Z15):** same size, place and screen, maximised or not, so Isobar comes up in the same spot when it starts with the computer. Kept per computer in `window.json` beside `folder.json`, never in a shared folder. Written once the window has been still for two seconds and at exit; a minimised window's place is ignored. On Windows the place is skipped if no screen would show the title bar (a monitor unplugged since), and Windows places it instead; under Wayland only the size applies. Settings → Appearance → Open the window where I left it turns it off. (eframe's own window memory needs its `persistence` feature, which Isobar doesn't build with, so `persist_window` did nothing before.)

## 0.8.0 – 2026-11-23

- **The user guide as a PDF:** each release now includes `isobar-user-guide.pdf` (A4, printed by Chrome from the guide with the app's own fonts) beside `isobar-user-guide.zip`. `docs/guide-pdf.cjs` makes it.
- **Steadier thermograph scales (issue 1):** temperature always covers at least −5° to 25° (20° to 80° in °F), widening only when the readings go past it; rain since midnight starts on a 10 mm scale, then 25 mm and 50 mm as the day passes each (0.4, 1 and 2 in), fitting itself beyond 50. Applies to the 24-hour chart and its 3, 7 and 30-day spans. Axis labels keep a decimal where the step needs one (2.5, 7.5).
- **Readout in the system tray (K1):** the temperature in a violet icon, and feels-like, wind, gusts, today's rain, humidity and pressure in its tooltip; click to bring Isobar forward, right-click for Show Isobar and Quit. Windows notification area; on Linux a StatusNotifierItem over D-Bus, so nothing extra to install. Settings → Appearance turns it off.
- **MX password in the system keychain (K3):** Windows Credential Manager, or the Secret Service (GNOME Keyring, KWallet) on Linux. A password already in `settings.json` moves across at the next start. Where there's no keychain, it stays in the file as before, and Settings says which.
- **Settings shared with a second computer (K5):** Settings → Sharing with another computer keeps `settings.json` and `tank-record.json` in a folder both can reach. Changes show up on the other within about ten seconds (the tank record within a minute); each computer keeps its own history and its own keychain password. If the folder's away, Isobar uses its own copy and sends anything saved meanwhile once it's back.

## 0.7.0 – 2026-11-06

- **Wind run and Beaufort force on Now (B5):** the Wind card adds the force and its name ("Force 3, gentle breeze") and today's wind run, from MX's `Beaufort`, `BeaufortDesc`, `HighBeaufortToday` and `WindRunToday` (or worked out from the average speed if MX doesn't send a force).
- **Wind run on Insights (H1):** this year's total against a whole year's average, the windiest month and day, the average day by month with this year over it, a month table and the five windiest days.
- **Records set each year (J2):** for every date, which year holds its warmest and coolest highs and lows; a warm bar up and a cold bar down for each year, a table, and the count a year would hold by chance.
- **Daily temperature range (J3):** each month's average range from low to high, normal and this year, with the widest and narrowest days on record.
- **More themes (Z7):** Warm paper, High contrast, Night and Blueprint, beside chart-paper Light and Dark.
- **Units of your choice (Z5):** Settings → Appearance → Units picks temperature (°C, °F), rain (mm, in), wind (km/h, m/s, mph, knots) and pressure (hPa, mb, inHg, kPa), each on its own or the station's. Every screen, report, the forecast and alert levels follow; the history stays stored as MX sends it.
- **Save as PDF (L4):** Reports → Save as PDF… makes the PDF straight away with the computer's own Edge, Chrome or Chromium printing in the background (no window), with the A4 print layout. Wide tables now fit the printed page.

## 0.6.0 – 2026-11-05

- **Temperature trend (J1):** Insights shows each year's average temperature against the station's normal, a bar a year, measured day by day against the normal for each date so part years compare fairly. The warmest and coolest whole years, and a fitted line in degrees a decade with a plain verdict on whether it's more than the swings from year to year.
- **Heating and cooling degree days (E1):** Seasons gives this year's heating and cooling degree days so far against normal and last year, by month (the current one against the same dates in other years) and for the last four seasons. MX's own figures when the dayfile has them, otherwise from each day's average against 18.3°C (65°F).
- **Almanac (L2):** a new report for a calendar year, finished or so far: the year against normal and how it ranks, a chart and table month by month, station records set and days that were the warmest or coldest for their date, the first and last frosts and hot days against their usual dates, the longest spells against the records, the wettest week, and the tank year.
- **Daily history as CSV (L5):** Reports → Daily history (CSV) saves every day's figures for any dates, 31 columns headed with their units, for Excel or LibreOffice.
- Charts draw bars below zero downwards (they were left out before).

## 0.5.0 – 2026-11-04

- **Nightly backup:** the history is always open while Isobar runs, so a backup program copying it can catch it half written. Once a day, at a time set in Settings → Nightly backup (21:00 to start with), Isobar writes a complete copy of the history (SQLite's `VACUUM INTO`) and the settings into a Backups folder, named by date, keeping the last seven. If the computer's off at that time, it makes the copy next time it runs. Back up now and Open the folder are beside it. The folder is Backups in your one folder, or Isobar backups in Documents.
- **All of Isobar's files in one folder:** Settings → Isobar's files shows where the settings, history and reports are, and keeps them all in one folder you choose (Documents is ideal for backups), in Settings, History and Reports folders. The settings move at once and the history when Isobar restarts, which a button does; a folder that already has Isobar's files is used as it is. Isobar warns about network folders, where the history could be damaged. Back to the usual folders works the same way.
- **Forecast screen:** *The week ahead* gives seven days for the station's location from Open-Meteo (weather in words, high and low, rain and its chance, wind and gusts, UV) and a 48-hour chart of temperature and chance of rain, in the station's units, fetched every hour. *The months ahead* is a pattern analysis from the station's own history: the last three full months against normal, the five past years most like them, and what followed, as odds for the next 3, 6 and 12 months and month by month, with the warming trend and a hit rate from testing the method on every past year.
- **Location:** Settings → Station has a longitude beside the latitude, and a place search that fills both in.
- **About Isobar:** the version, and where the settings and history are kept, at the foot of Settings.
- **Rain stays as recorded on the thermograph:** rain that fell earlier in a day no longer drops out of the running total as the 24-hour window slides past it.

## 0.4.2 – 2026-10-23

- **Rain on the longer thermograph spans:** 3, 7 and 30 days show rain since midnight too, starting again each midnight, from MX's logs; until those arrive, the daily highs and lows come with a bar for each day's rain. Before, rain only showed over 24 hours.
- **Span buttons under the chart:** on Now, the 24 hours / 3 / 7 / 30 days buttons (and Temperature, to go back) sit in their own row under the big chart, above the cards, rather than inside it. Buttons across Isobar have the same rounded corners as the side rail's highlight.
- **Tanks count today so far:** the level was the end of yesterday, as the station's daily history stops there. It now adds today: the rain so far from the live reading, and the day's use in proportion to the time of day. The Tanks page says "full now", and the Now card, the charts and the outlook start from it.

## 0.4.1 – 2026-10-20

- **Open in browser on Linux:** reports now go to an `Isobar reports` folder in Documents, where sandboxed browsers (snap and Flatpak Firefox) are allowed to read them; before, they went to a hidden folder they can't see. Isobar tries `xdg-open`, then `gio open`, then the default browser, and if none opens the page it says why and where the report is saved. Before, it only checked that xdg-open started.

## 0.4.0 – 2026-10-20

- **Reports (L1, L3):** a new Reports screen. *Monthly* and *yearly climate summaries* in the NOAA layout: each day's (or month's) mean, high and low with times, heating and cooling degree days, rain, average wind, peak gust and dominant direction, with totals, day counts and departures from the station's own normal. *Month in review*: one printable page with the headline figures against normal, charts of temperature and rain against each date's normal, the wind rose, records broken, notable days and a day-by-day table. Open any of them in the browser, or save as HTML (the summaries also as text, as Cumulus writes them).
- **Feels like card (B8, B3):** apparent temperature with today's range, wind chill with today's low, heat index and humidex with today's highs; times on hover. Its big chart shows feels like against the temperature.
- **Humidity card (B3, B7):** today's dew point range, and MX's cloud base.
- **Station stopped sending (A3):** when MX says the station has stopped sending data, Now and the side rail say so in amber, and a desktop alert goes off once (Settings → Alerts).
- **Now with eight cards:** one row while each card has room, otherwise two even rows.
- **Wind roses by season (H2):** Insights → Prevailing wind → By season, named for the station's hemisphere.
- **Gust factor (H3):** the day's peak gust over its highest average, by month, with the gustiest days on record.
- **Comfort (E2):** Seasons counts days as dry, comfortable, sticky or oppressive by their highest dew point, this year against normal by now, and the average days a month in each.
- **Indoors (E3):** Seasons shows how the house holds its heat, from MX's logs or Isobar's own readings: its daily swing against the outside's, how many hours its warmest comes after the outside's, and its overnight half-life (how long from 22:00 to 05:00 it takes to lose half its lead over the outside), by month.

## 0.3.0 – 2026-10-19

- **User guide:** `docs/guide/index.html`, also attached to each release as `isobar-user-guide.zip`. Every screen, what each figure means and how it's worked out, where Isobar keeps things, backups and troubleshooting, with screenshots.
- **Detailed history from MX's logs (K4):** Isobar fetches MX's monthly log files (a reading every 10 minutes or so) in the background, newest month first, and keeps the current month topped up. Health shows the progress. With them, Insights gives the true biggest 24-hour pressure falls (with the time of the low) and splits each year's rain by how hard it fell, in mm an hour. Isobar keeps at most one reading per 10 minutes: a station logging every minute has each 10 minutes combined (averages, with the highest gust and rain rate and the latest rain totals), about 3 MB a year instead of 30. A history stored by an earlier build is thinned the same way, once, when Isobar starts.
- **Any card in the big chart (Z6):** click a card on Now to show it in the chart above, over a span that suits it: pressure over 3 days, rain as daily totals over 7 days, tanks over 3 months, the rest over 24 hours. Chips change the span (up to 30 days, 3 months for rain, a year for tanks); click the card again, or Temperature, to go back. Long spans use MX's logs, or daily highs and lows until they've arrived.
- **Choose and arrange the cards on Now (Z3, Z4):** Settings → Now screen turns cards on and off; drag a card by its name on Now to move it. Isobar remembers the order, and Settings can put it back.
- **Tanks card on Now:** litres, how full, days of water with no rain, and the last 30 days caught and overflowed, with a 30-day line.
- **Rain intensity (G1):** Insights shows each year's rain split by how heavy the day was (light, moderate, heavy, very heavy), and the wettest hours on record.
- **Dry spell (G2):** dry days in a row to the last day on record, against the longest dry spell at this time of year and on record, and how many years had one this long now.
- **Biggest pressure falls (I2):** the ten deepest drops from one day's highest pressure to the next day's lowest, one per storm, with that day's peak gust and rain.
- **Three-hour pressure tendency (I1):** the pressure card says how pressure has moved over three hours in forecasters' words (steady, rising slowly, falling quickly and so on), with the change. A fall of 3.6 hPa or more shows in amber.
- **Rainwater tank settings are clearer:** the example values in the boxes read "e.g. 385", so they don't look filled in; a note says when the tank details aren't saved yet; and an import that can't open the file suggests closing it in Excel first.
- **Windows file details:** the .exe now carries its company, copyright, version and original file name, and a standard application manifest, so it looks less unfamiliar to antivirus checks. Each release also lists SHA-256 checksums (`SHA256SUMS.txt`) to check a download against.
- **Wind in light air (A1):** when the average wind is below about 3 km/h (or the same in the station's units), the dial and its text use MX's 10-minute average bearing, which reads truer than the latest. The text says "Calm" or "Light" when it does.
- **24-hour times (A2):** times show as 16:52 by default, including chart axes and the station's own times, which MX 5 sends as "4:52 PM". Settings → Appearance → Times switches to 12-hour.
- **Sun (B1, B2):** sunrise, sunset and day length (moonrise and moonset on hover), sunshine hours today, and a cloudiness gauge: the sunshine now against what a clear sky would give at this time of day, read as clear, hazy, cloudy or overcast.
- **Rain (B4):** the rain rate always shows, plus yesterday, the last 24 hours, this week, the current storm's total and start, and when it last rained.
- **Indoor (B6):** a sixth card with indoor temperature and humidity, how it compares with outside, and a 24-hour line of inside against outside. It appears when the station reports indoor readings.
- **Rain on the thermograph (Z2):** rain since midnight as a line with a fill underneath, on its own scale at the right. Isobar adds up the rain itself, so the total starts again at midnight even when the station's rain day starts at 9am. It shows once there's been rain in the last 24 hours.
- **Compact cards on Now:** the instrument cards are smaller (readings, wind dial, sparklines and text), sized to their content, and sit in one row on any window from about 1,300 px wide, so the whole of Now fits on a 1080p screen, or a 1440 × 900 one. Now also uses more of a wide screen than the other pages.
- **Gaps in the 24-hour charts:** a stretch of more than 20 minutes with no readings (Isobar closed, or the station offline) now shows as a break, not a straight line across it.
- **Filling gaps from MX:** Isobar fetches MX's recent detail (up to three days, a reading a minute) when it starts and again after any gap of more than 15 minutes, such as the computer sleeping or the station being unreachable, so the 24-hour charts fill in. Settings → History shows how many readings the last fill brought, or why MX didn't send them.
- **Dashed lines** (the dew point on the thermograph) stay even with a reading a minute; before, they broke up into dots.
- **Seasons page (D1, D2, D3, F1, F2):** a new page for the year's rhythm.
  - *Water balance:* rain less evaporation as a running total for this month, season or year, against the normal and the range of other years. It uses the station's own evapotranspiration, or estimates it from each day's temperatures when the station doesn't record it.
  - *Frost:* the average first and last frost, frost nights a year and this year so far, with a calendar of every frost night on record. Choose 0° or 2° (nights that frost the grass).
  - *Growing degree days:* this growing year's running total against every other year, with base 10° or 5°.
  - *Sunshine:* hours each month against normal, the sunniest and dullest months, and a table by calendar month.
  - *Day length:* through the year at the station's latitude, with the average sunshine against it.
  - Seasons follow the station's hemisphere.
- **Tanks page (D4):** for houses on rainwater. How full the tanks are, worked out day by day from the rain, the roof area and what the house uses; how many days the water lasts with no rain; and whether it would last a year with the rain of each past year. A chart shows the level for the last year (or everything) and a year ahead, and a table gives each year's rain, litres caught, used and overflowed, and the lowest level. The level chart covers 3 months, 12 months, everything or chosen dates (an end date after today adds the outlook up to it). Overflow shows as bars on the level chart, in the last 30 days, and for the year ahead (what the past years' rain would spill). Set it up in Settings → Rainwater tanks: roof area, one to four tanks (each with its own size and, optionally, inside diameter; they are taken as linked), daily use, a level to keep above, and a known level ("full", litres, or a measured depth such as 1350 mm).
- **Import a tank record:** a spreadsheet you've kept (Excel, LibreOffice or CSV) with Date and mm columns, and optionally Use and Adjust. Its rain fills in the days before your station's history, and its daily use and adjustments replace the usual figure on those days.
- **Latitude (Settings → Station):** used for day length and the evaporation estimate. Leave it empty and Isobar works it out from the day's sunrise and sunset.
- **Health page (C1):** whether it's the station or the weather. It shows the link to MX, MX's own "data stopped" flag, its alarms, its version, when the rain gauge last tipped, missing and incomplete days in the history, and gaps in the last 24 hours of readings. A dot beside Health in the rail means something needs a look. Update notices from MX don't count.
- **Side rail (Z1):** the « button beside the name hides the rail to a narrow strip; point at the strip to slide the rail out over the screen, and use the pin to keep it open. Isobar remembers the choice.

## 0.2.0 – 2026-10-17

A rewrite as one native Rust program. Isobar is now a single `isobar.exe` on Windows and a single `isobar` on Linux, with nothing else to install: no web view, no Node.

- The window is eframe/egui. Charts, the wind dial and wind roses are drawn by hand in the chart-paper look, with the same screens as before: Now, History, Compare, Insights and Settings.
- Charts show a read-out on hover, and on History and Compare you can drag across one to zoom in (double-click to zoom out).
- The analytics (normals, anomalies, summaries, records, the climate table) moved from TypeScript into `isobar-core`, with tests.
- **Try the demo station** on first run, or `isobar --demo`, shows eight years of made-up weather without touching your settings.
- Settings shows "Unsaved changes", checks the alert boxes are numbers before saving, and asks before deleting local history.
- Settings and history stay where the first version kept them, so nothing needs setting up again.
- GitHub Actions builds both programs and publishes them on the Releases page.

## 0.1.0 – 2026-10-17

The first version, built in a claude.ai conversation: Tauri 2 with a TypeScript UI. Kept on the `tauri-original` branch.
