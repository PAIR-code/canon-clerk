# Runbook: Emergency TLS Certificate Rotation (Edge Ingress)

- **Service:** `edge-ingress`
- **Escalation:** Security On-Call (`sec-oncall@example.internal`)
- **Alert:** `EdgeTlsCertExpiringUnder24h` or suspected private key compromise

## Immediate Triage

1. Inspect the active certificate serial and expiry on the public endpoint:
   ```bash
   openssl s_client -connect api.example.com:443 -servername api.example.com </dev/null 2>/dev/null \
     | openssl x509 -noout -serial -dates
   ```
2. Confirm whether automated ACME renewal failed by checking `cert-manager` logs:
   ```bash
   kubectl -n ingress logs deploy/cert-manager --since=30m | grep -i error
   ```

## Rotation Procedure

1. Issue a fresh certificate bundle from the internal PKI vault:
   ```bash
   vault write -format=json pki_edge/issue/api-prod common_name=api.example.com ttl=720h > /tmp/cert.json
   ```
2. Apply the new TLS secret atomically to the `ingress` namespace:
   ```bash
   kubectl -n ingress create secret tls edge-api-tls \
     --cert=/tmp/cert.crt --key=/tmp/cert.key --dry-run=client -o yaml | kubectl apply -f -
   ```
3. Trigger a rolling reload of Envoy ingress pods and shred `/tmp/cert.*`.

## Verification & Rollback

- Re-run the `openssl s_client` check above and confirm the new serial is served
  across all edge PoPs with zero TLS handshake errors in Grafana.
- **Rollback:** If clients report chain validation errors, re-apply the previous
  secret revision from `kubectl -n ingress rollout undo` / Vault version `N-1`.
