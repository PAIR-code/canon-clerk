/**
 * @license
 * Copyright 2026 Google LLC
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

(() => {
  // biome-ignore lint/suspicious/noRedundantUseStrict: inlined in a classic <script> tag
  "use strict";

  const tip = document.getElementById("svg-tip");

  function showTip(ev, text) {
    if (!tip || !text) return;
    tip.textContent = text;
    tip.classList.add("visible");
    const pad = 14;
    let x = ev.clientX + pad;
    let y = ev.clientY + pad;
    const r = tip.getBoundingClientRect();
    if (x + r.width > window.innerWidth - 8) x = ev.clientX - r.width - pad;
    if (y + r.height > window.innerHeight - 8) y = ev.clientY - r.height - pad;
    tip.style.left = `${x}px`;
    tip.style.top = `${y}px`;
  }

  function hideTip() {
    if (tip) tip.classList.remove("visible");
  }

  function focusTrial(id) {
    if (!id) return;
    const el = document.getElementById(`trial-${id}`);
    if (el) {
      el.open = true;
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }

  for (const el of document.querySelectorAll("[data-tip]")) {
    el.addEventListener("mousemove", (ev) => {
      showTip(ev, el.getAttribute("data-tip"));
    });
    el.addEventListener("mouseleave", hideTip);
  }

  for (const el of document.querySelectorAll("[data-trial]")) {
    el.addEventListener("click", (ev) => {
      if (el.tagName === "A") ev.preventDefault();
      focusTrial(el.getAttribute("data-trial"));
    });
  }

  let activeFilter = "docketed";
  let activeLayout = "compact";

  function applyMatrixState() {
    const compactTbl = document.getElementById("matrix-compact");
    const gridTbl = document.getElementById("matrix-grid");
    if (compactTbl && gridTbl) {
      const showGrid =
        activeLayout === "grid" &&
        activeFilter !== "dismissed" &&
        activeFilter !== "pruned";
      compactTbl.classList.toggle("hidden", showGrid);
      gridTbl.classList.toggle("hidden", !showGrid);
    }
    for (const tr of document.querySelectorAll("tr.matrix-row")) {
      const fate = tr.getAttribute("data-fate") || "";
      let show = false;
      if (activeFilter === "docketed")
        show = fate !== "docket_dismissed" && fate !== "classify_pruned";
      else if (activeFilter === "active")
        show = fate === "fail" || fate === "audit_pass" || fate === "vetted";
      else if (activeFilter === "contested")
        show = fate === "fail" || fate === "audit_pass";
      else if (activeFilter === "fail") show = fate === "fail";
      else if (activeFilter === "dismissed") show = fate === "docket_dismissed";
      else if (activeFilter === "pruned") show = fate === "classify_pruned";
      else show = true;
      tr.classList.toggle("hidden", !show);
    }
  }

  for (const btn of document.querySelectorAll("[data-filter]")) {
    btn.addEventListener("click", () => {
      for (const b of document.querySelectorAll("[data-filter]")) {
        b.setAttribute("data-active", "false");
      }
      btn.setAttribute("data-active", "true");
      activeFilter = btn.getAttribute("data-filter") || "docketed";
      applyMatrixState();
    });
  }

  for (const btn of document.querySelectorAll("[data-layout]")) {
    btn.addEventListener("click", () => {
      for (const b of document.querySelectorAll("[data-layout]")) {
        b.setAttribute("data-active", "false");
      }
      btn.setAttribute("data-active", "true");
      activeLayout = btn.getAttribute("data-layout") || "compact";
      applyMatrixState();
    });
  }

  applyMatrixState();
})();
