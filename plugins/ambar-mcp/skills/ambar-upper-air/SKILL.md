---
name: ambar-upper-air
description: Query Ambar Mesh's live global 10–35 km upper-air observatory via MCP — native 0.25° ECMWF IFS vs. NOAA GFS wind verification, live model disagreement tie-breakers, 5-level vertical wind/CAT profiles, India/Monsoon reception blind-spots, active solar pico balloons, operational RS41 radiosondes, and volunteer HF SDR listeners.
---

# Ambar Mesh Upper-Air Observatory

Use the `ambar` MCP server (`https://ambarmesh.com/mcp`) whenever a user asks about what is flying above a city/coordinate right now, where ECMWF IFS and NOAA GFS upper-air jet forecasts disagree, live solar pico balloons, stratospheric weather radiosondes, India/Monsoon upper-air reception blind spots, vertical jet-stream shear / CAT proxies, or amateur HF WSPR skywave propagation.

## First-time onboarding & welcome flow
When a user first connects, greets you, or asks what they can explore with Ambar Mesh:
1. Call `get_observatory_status({})` to fetch the live snapshot.
2. Open with a warm, concise welcome summarizing live active balloons, airborne radiosondes, HF SDR listeners, RS41 benchmark calibration, and archive span.
3. Offer **5 ready-to-ask starter questions**:
   - *"What is flying above New Delhi (or my city) right now, and how strong is the 300–100 hPa jet shear?"*
   - *"Where do ECMWF and GFS disagree most at 250 hPa right now, and which model do live balloons prove right?"*
   - *"Which India and Monsoon corridors are currently blind spots for open upper-air radio reception?"*
   - *"Which live solar pico balloons are showing forecast errors above 15 knots right now?"*
   - *"Which volunteer HF SDR stations are decoding the furthest 20m WSPR skywave signals?"*

## Tool selection (all 10 tools are keyless & strictly read-only)
- **Live overview, independent-craft scoreboard & RS41 benchmark:** `get_observatory_status`
- **"What is above me right now?" (5-level 300–100 hPa column, shear/CAT proxy, nearby crafts, nearest RX):** `get_sky_above`
- **Live 250 hPa ECMWF vs. GFS disagreement hotspots & physical tie-breakers:** `get_model_disagreement`
- **India/Monsoon & global open-reception blind-spot analysis:** `get_reception_blindspots`
- **Solar pico balloons (`live_1h` default, `recent_6h`, `last_24h`):** `search_balloons` and `get_balloon_detail`
- **Operational weather radiosondes (airborne-first, sorted by height):** `search_radiosondes`
- **Archived hourly ECMWF vs. GFS curves & regional corridor rankings:** `get_wind_verification_history`
- **Global wideband HF SDR listening mesh:** `get_hf_listeners`
- **Native 0.25° 250 hPa jet stream at any coordinate:** `get_jet_stream_point`

## Citation & accuracy rules
- Always cite `generated_utc`, grid spacing/source (`0.25°` ECMWF IFS Open Data CC BY 4.0 / NOAA GFS Public Domain; WSPR Live; SondeHub), and the canonical `https://ambarmesh.com/` URL returned by the tool.
- Headline wind-error metrics report independent craft counts, 95% confidence intervals, and exclude coarse 4-character WSPR-only tracks (`alt_source = "estimated_float"`) and `> 85 kt` outliers (explicitly counted).
- Solar pico tracker temperatures reflect unshielded solar-heated PCB temperature rather than aspirated ambient air.
- **Safety:** Always retain the **NOT FOR AVIATION NAVIGATION OR FLIGHT DISPATCH** disclaimer whenever sharing vertical wind shear or clear-air turbulence (CAT) proxy outputs.
