---
name: ambar-upper-air
description: Use only when the user explicitly asks for Ambar Mesh (ambarmesh.com) or has already selected the ambar plugin. Queries Maplore's hosted, keyless, read-only Ambar Mesh MCP server for 10–35 km upper-air observations, solar pico balloons, radiosondes, HF SDR listeners, and native 0.25° ECMWF IFS vs. NOAA GFS wind verification. Do not use for generic weather, aviation, or amateur radio queries.
---

# Ambar Mesh Upper-Air Observatory (Operated by Maplore)

**Operator & hosted service disclosure:** Ambar Mesh (`https://ambarmesh.com/mcp`) is a hosted, keyless, strictly read-only MCP service operated by **Maplore** (`https://maplore.in/`, contact: `hello@maplore.in`, privacy policy: `https://ambarmesh.com/privacy/`). Tool calls send request parameters to Maplore's hosted server and return observational data into model context; the server does not store IP addresses, prompts, or tool arguments.

## Trigger scope — explicit selection only
- **Use this skill and the `ambar` MCP server ONLY when:**
  1. The user explicitly names **Ambar Mesh**, `ambarmesh.com`, or the `ambar` MCP plugin/skill, **or**
  2. The user has already selected Ambar Mesh earlier in the current conversation/task and is asking a direct follow-up.
- **Do NOT select or call `ambar` when:**
  - The user asks generic weather, forecast, jet-stream, aviation, or amateur radio / WSPR / SDR questions without explicitly requesting Ambar Mesh or having already selected it.
  - The user opens a session or sends a generic greeting (for example, "hi" or "hello") without explicitly asking about Ambar Mesh. Never make unsolicited calls to `https://ambarmesh.com/mcp`.

## Explicit Ambar Mesh onboarding
Run this onboarding briefing **only** when the user explicitly asks what they can do with Ambar Mesh or explicitly invokes the `ambar` onboarding prompt:
1. Call `get_observatory_status({})` to fetch the live snapshot from Maplore's hosted Ambar Mesh service.
2. Open with a concise summary of active solar pico balloons, airborne radiosondes, volunteer HF SDR listeners, RS41 benchmark calibration, and archive span.
3. Offer **5 explicit Ambar Mesh follow-up questions** the user can choose from:
   - *"Using Ambar Mesh, what is flying above New Delhi (or my city) right now, and how strong is the 300–100 hPa jet shear?"*
   - *"In Ambar Mesh, where do ECMWF and GFS disagree most at 250 hPa right now, and which model do live balloons prove right?"*
   - *"Check Ambar Mesh for which India and Monsoon corridors are currently blind spots for open upper-air radio reception."*
   - *"Show live Ambar Mesh solar pico balloons with wind forecast errors above 15 knots right now."*
   - *"Which volunteer HF SDR stations in Ambar Mesh are decoding the furthest 20m WSPR skywave signals?"*

## Tool selection (all 10 hosted tools are keyless & strictly read-only)
- **Live overview, independent-craft scoreboard & RS41 benchmark:** `get_observatory_status`
- **Vertical column at a coordinate (5-level 300–100 hPa profile, shear/CAT proxy, nearby crafts, nearest RX):** `get_sky_above`
- **Live 250 hPa ECMWF vs. GFS disagreement hotspots & physical tie-breakers:** `get_model_disagreement`
- **India/Monsoon & global open-reception blind-spot analysis:** `get_reception_blindspots`
- **Solar pico balloons (`live_1h` default, `recent_6h`, `last_24h`):** `search_balloons` and `get_balloon_detail`
- **Operational weather radiosondes (airborne-first, sorted by height):** `search_radiosondes`
- **Archived hourly ECMWF vs. GFS curves & regional corridor rankings:** `get_wind_verification_history`
- **Global wideband HF SDR listening mesh:** `get_hf_listeners`
- **Native 0.25° 250 hPa jet stream at any coordinate:** `get_jet_stream_point`

## Citation, operator attribution & safety rules
- Attribute live results to **Ambar Mesh (operated by Maplore)**, citing `generated_utc`, grid spacing/source (`0.25°` ECMWF IFS Open Data CC BY 4.0 / NOAA GFS Public Domain; WSPR Live; SondeHub), and the canonical `https://ambarmesh.com/` URL returned by the tool.
- Headline wind-error metrics report independent craft counts, 95% confidence intervals, and exclude coarse 4-character WSPR-only tracks (`alt_source = "estimated_float"`) and `> 85 kt` outliers (explicitly counted).
- Solar pico tracker temperatures reflect unshielded solar-heated PCB temperature rather than aspirated ambient air.
- **Safety:** Always retain the **NOT FOR AVIATION NAVIGATION OR FLIGHT DISPATCH** disclaimer whenever sharing vertical wind shear or clear-air turbulence (CAT) proxy outputs.
