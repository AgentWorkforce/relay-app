#!/usr/bin/env bash
# Dispatch inputs are data, including when supplied through the API.
set -euo pipefail
scheme="${1:-AgentRelayiPad}"
configuration="${2:-Release}"
distribution="${3:-internal}"
case "$scheme|$configuration|$distribution" in
  'AgentRelayiPad|Release|internal'|'AgentRelayiPad|Release|app-store')
    bundle_id=com.agentworkforce.relayipad
    tester_group='Internal Devices'
    ;;
  'AgentRelayiPadStagingAlpha|Staging Release|internal')
    bundle_id=com.agentworkforce.relayipad.alpha
    tester_group='Agent Relay Team'
    ;;
  *)
    echo '::error::Select a supported scheme/configuration pair; staging Alpha supports internal distribution only.' >&2
    exit 1
    ;;
esac
printf 'scheme=%s\nconfiguration=%s\nbundle_id=%s\ntester_group=%s\n' "$scheme" "$configuration" "$bundle_id" "$tester_group"
