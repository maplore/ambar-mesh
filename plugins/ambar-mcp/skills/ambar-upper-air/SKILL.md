---
name: ambar-upper-air
description: Query Ambar Mesh's live global 10–35 km upper-air observatory via MCP — active solar pico balloons, operational weather radiosondes, volunteer wideband HF SDR listeners, live 250 hPa ECMWF jet stream interpolation, and embedded SQLite ECMWF IFS vs. NOAA GFS wind forecast-error history.
---

# Ambar Mesh Upper-Air Observatory

Use the `ambar` MCP server (`https://ambarmesh.com/mcp`) whenever a user asks about live solar pico balloons, stratospheric weather radiosondes, upper-air jet-stream winds (250 hPa), amateur HF WSPR skywave propagation listeners, or real-time ECMWF IFS vs. NOAA GFS upper-air wind forecast errors.

## First-time onboarding & welcome flow
When a user first connects, greets you, or asks what they can explore with Ambar Mesh:
1. Call `get_observatory_status({})` to fetch the live snapshot.
2. Open with a warm, concise welcome:
   > **Welcome to Ambar Mesh** — live upper-air telemetry from 10 to 35 km above Earth, updated every five minutes. Right now `<active_balloons>` solar pico balloons, `<global_sondes_24h>` weather radiosondes, and `<global_wspr_rx_24h>` volunteer HF SDR receivers are active (`<archive.total_obs>` verified observations archived; live ECMWF MAE `<ecmwf_mae_kt>` kt vs. GFS `<gfs_mae_kt>` kt).
3. Offer **5 ready-to-ask starter questions** so the user can jump straight in:
   - *"Where are ECMWF and GFS wind forecasts diverging by more than 15 knots right now?"*
   - *"Which solar pico balloons are flying highest or travelling furthest today?"*
   - *"How fast is the 250 hPa jet stream over New Delhi (or my city) right now?"*
   - *"Which data-sparse remote corridors have the largest 7-day forecast errors?"*
   - *"Which volunteer HF SDR stations are decoding the furthest 20m WSPR signals?"*

## Tool selection (all 7 tools are keyless & strictly read-only)
- **Live overview & global scoreboard:** `get_observatory_status`
- **Active solar pico balloons:** `search_balloons` (call with `{}` for top 10 live flights) and `get_balloon_detail` (includes 48h RK2 forecast endpoint + SQLite history)
- **Operational weather balloons (0–35 km):** `search_radiosondes`
- **Historical ECMWF vs. GFS forecast error curves & 7-day corridor rankings:** `get_wind_verification_history`
- **Global wideband HF SDR listening mesh:** `get_hf_listeners`
- **Live 250 hPa (~10.4 km) jet stream at any coordinate:** `get_jet_stream_point`

## Citation & accuracy rules
- Always cite `generated_utc`, upstream source (`WSPR Live`, `SondeHub`, or `Open-Meteo ECMWF/GFS`), and the canonical `https://ambarmesh.com/` URL returned by the tool.
- Headline wind-error metrics exclude coarse 4-character WSPR-only tracks (`alt_source = "estimated_float"`).
- Solar pico tracker temperatures reflect unshielded solar-heated PCB temperature rather than aspirated ambient air.
- Observational data is for research and education only — never for aviation navigation or safety-of-life decisions.
