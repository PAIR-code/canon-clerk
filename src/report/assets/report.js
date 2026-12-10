(function () {
  var tip = document.getElementById("svg-tip");
  function showTip(ev, text) {
    if (!tip || !text) return;
    tip.textContent = text;
    tip.classList.add("visible");
    var pad = 14, x = ev.clientX + pad, y = ev.clientY + pad;
    var r = tip.getBoundingClientRect();
    if (x + r.width > window.innerWidth - 8) x = ev.clientX - r.width - pad;
    if (y + r.height > window.innerHeight - 8) y = ev.clientY - r.height - pad;
    tip.style.left = x + "px";
    tip.style.top = y + "px";
  }
  function hideTip() { if (tip) tip.classList.remove("visible"); }
  function focusTrial(id) {
    if (!id) return;
    var el = document.getElementById("trial-" + id);
    if (el) { el.open = true; el.scrollIntoView({ behavior: "smooth", block: "center" }); }
  }

  document.querySelectorAll("[data-tip]").forEach(function (el) {
    el.addEventListener("mousemove", function (ev) { showTip(ev, el.getAttribute("data-tip")); });
    el.addEventListener("mouseleave", hideTip);
  });
  document.querySelectorAll("[data-trial]").forEach(function (el) {
    el.addEventListener("click", function () { focusTrial(el.getAttribute("data-trial")); });
  });

  var activeFilter = "docketed";
  var activeLayout = "compact";
  function applyMatrixState() {
    var compactTbl = document.getElementById("matrix-compact");
    var gridTbl = document.getElementById("matrix-grid");
    if (compactTbl && gridTbl) {
      var showGrid = activeLayout === "grid" && activeFilter !== "dismissed";
      compactTbl.classList.toggle("hidden", showGrid);
      gridTbl.classList.toggle("hidden", !showGrid);
    }
    document.querySelectorAll("tr.matrix-row").forEach(function (tr) {
      var fate = tr.getAttribute("data-fate") || "";
      var show = false;
      if (activeFilter === "docketed") show = fate !== "docket_dismissed";
      else if (activeFilter === "active") show = fate === "fail" || fate === "audit_pass" || fate === "vetted";
      else if (activeFilter === "contested") show = fate === "fail" || fate === "audit_pass";
      else if (activeFilter === "fail") show = fate === "fail";
      else if (activeFilter === "dismissed") show = fate === "docket_dismissed";
      else show = true;
      tr.classList.toggle("hidden", !show);
    });
  }

  document.querySelectorAll("[data-filter]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      document.querySelectorAll("[data-filter]").forEach(function (b) { b.setAttribute("data-active", "false"); });
      btn.setAttribute("data-active", "true");
      activeFilter = btn.getAttribute("data-filter") || "docketed";
      applyMatrixState();
    });
  });
  document.querySelectorAll("[data-layout]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      document.querySelectorAll("[data-layout]").forEach(function (b) { b.setAttribute("data-active", "false"); });
      btn.setAttribute("data-active", "true");
      activeLayout = btn.getAttribute("data-layout") || "compact";
      applyMatrixState();
    });
  });
  applyMatrixState();
})();
