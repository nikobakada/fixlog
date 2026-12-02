(function () {
    "use strict";

    const state = {
        vault: { customers: [], records: [] },
        webdav: {
            server_url: "",
            username: "",
            password: "",
            remote_dir: "/RepairTracker/",
            auto_sync: true,
            last_sync_at: null,
            last_sync_message: null,
        },
        view: "records",
        filter: {
            customer_id: "",
            customer_type: "",
            phone: "",
            customer_name: "",
            company_name: "",
            repair_date: "",
            date_from: "",
            date_to: "",
            keyword: "",
            unpaid_only: false,
            quick_date_tag: "",
        },
        custSearch: "",
        custType: "",
        editingRecordId: null,
        editingRecordCustomerType: "company",
        editingCustomerId: null,
        editingCustomerType: "company",
    };

    const $ = (id) => document.getElementById(id);

    function esc(str) {
        return String(str || "")
            .replace(/&/g, "&amp;")
            .replace(/</g, "&lt;")
            .replace(/>/g, "&gt;")
            .replace(/"/g, "&quot;")
            .replace(/'/g, "&#39;");
    }

    function formatCents(cents) {
        const n = Number(cents || 0);
        const sign = n < 0 ? "-" : "";
        const abs = Math.abs(Math.round(n));
        return `${sign}${Math.floor(abs / 100)}.${String(abs % 100).padStart(2, "0")}`;
    }

    function todayYmd() {
        const d = new Date();
        return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    }

    function offsetDaysYmd(days) {
        const d = new Date(Date.now() + days * 86400000);
        return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    }

    function currentYearMonth() {
        const d = new Date();
        return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
    }

    function prevMonthRange() {
        const d = new Date();
        const firstThis = new Date(d.getFullYear(), d.getMonth(), 1);
        const lastPrev = new Date(firstThis.getTime() - 86400000);
        const ym = `${lastPrev.getFullYear()}-${String(lastPrev.getMonth() + 1).padStart(2, "0")}`;
        return {
            from: `${ym}-01`,
            to: `${ym}-${String(lastPrev.getDate()).padStart(2, "0")}`,
        };
    }

    function normPhone(p) {
        return String(p || "").replace(/[\s-]/g, "").toLowerCase();
    }

    function customerDisplayTitle(c) {
        const comp = (c.company_name || "").trim();
        const name = (c.name || "").trim();
        if (c.customer_type === "company" && comp && name) return `${comp} · ${name}`;
        if (comp && !name) return comp;
        if (!comp && name) return name;
        if (comp && name) return `${name} (${comp})`;
        return (c.phone || "").trim() || "未命名客户";
    }

    function toast(msg, isError = false) {
        const box = $("toast-container");
        const el = document.createElement("div");
        el.className = isError ? "toast-item error" : "toast-item";
        el.textContent = msg;
        box.appendChild(el);
        setTimeout(() => el.remove(), 3400);
    }

    async function api(method, path, body) {
        const opts = {
            method,
            headers: { Accept: "application/json" },
        };
        if (body !== undefined) {
            opts.headers["Content-Type"] = "application/json";
            opts.body = JSON.stringify(body);
        }
        const res = await fetch(path, opts);
        const json = await res.json();
        if (!json.ok) {
            throw new Error(json.error || "请求失败");
        }
        return json.data;
    }

    function activeCustomers() {
        return (state.vault.customers || [])
            .filter((c) => !c.deleted_at)
            .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0));
    }

    function activeRecords() {
        return (state.vault.records || [])
            .filter((r) => !r.deleted_at)
            .sort((a, b) => {
                const cmp = String(b.repair_date || "").localeCompare(String(a.repair_date || ""));
                if (cmp !== 0) return cmp;
                return (b.updated_at || 0) - (a.updated_at || 0);
            });
    }

    function filteredRecords() {
        const f = state.filter;
        const qPhone = normPhone(f.phone);
        const qName = f.customer_name.trim().toLowerCase();
        const qComp = f.company_name.trim().toLowerCase();
        const qKw = f.keyword.trim().toLowerCase();
        const tokens = qKw ? qKw.split(/\s+/) : [];

        return activeRecords().filter((r) => {
            if (f.customer_id && r.customer_id !== f.customer_id) return false;
            if (f.customer_type && r.customer_type !== f.customer_type) return false;
            if (f.unpaid_only && r.payment_status !== "unpaid") return false;
            if (qPhone && !normPhone(r.customer_phone).includes(qPhone)) return false;
            if (qName && !String(r.customer_name || "").toLowerCase().includes(qName)) return false;
            if (qComp && !String(r.company_name || "").toLowerCase().includes(qComp)) return false;
            if (f.repair_date && r.repair_date !== f.repair_date) return false;
            if (f.date_from && r.repair_date < f.date_from) return false;
            if (f.date_to && r.repair_date > f.date_to) return false;

            for (const tk of tokens) {
                const hit =
                    String(r.customer_name || "").toLowerCase().includes(tk) ||
                    normPhone(r.customer_phone).includes(tk) ||
                    String(r.company_name || "").toLowerCase().includes(tk) ||
                    String(r.room_number || "").toLowerCase().includes(tk) ||
                    String(r.repair_content || "").toLowerCase().includes(tk) ||
                    String(r.notes || "").toLowerCase().includes(tk) ||
                    String(r.repair_date || "").toLowerCase().includes(tk);
                if (!hit) return false;
            }
            return true;
        });
    }

    function renderSyncStatus() {
        const w = state.webdav;
        const tsStr = w.last_sync_at
            ? new Date(w.last_sync_at).toLocaleString("zh-CN", { hour12: false })
            : "尚未同步";
        $("sync-Indicator").textContent = w.server_url
            ? `WebDAV 已连接 (${w.server_url}) · 最近更新：${tsStr}`
            : "支持连接 WebDAV 直接展示同步记录 · 内置局域网 WebDAV (/dav/) 已就绪";

        $("wd-server-url").value = w.server_url || "";
        $("wd-username").value = w.username || "";
        $("wd-password").value = w.password || "";
        $("wd-remote-dir").value = w.remote_dir || "/RepairTracker/";
        $("wd-auto-sync").checked = !!w.auto_sync;
        $("wd-status-box").textContent = w.last_sync_message
            ? `🕒 ${tsStr} — ${w.last_sync_message}`
            : "配置完成后点击「保存并从 WebDAV 读取数据」，即可直接拉取并显示安卓端同步的维修记录。";
    }

    function renderCustomerSelects() {
        const custs = activeCustomers();
        const curFilterCid = state.filter.customer_id;

        let filterOpts = `<option value="">全部已创建客户 (${custs.length})</option>`;
        let modalOpts = `<option value="">-- 手填新客户或点选已有客户 --</option>`;

        for (const c of custs) {
            const label = customerDisplayTitle(c) + (c.phone ? ` (${c.phone})` : "");
            filterOpts += `<option value="${esc(c.id)}" ${c.id === curFilterCid ? "selected" : ""}>${esc(label)}</option>`;
            modalOpts += `<option value="${esc(c.id)}">${esc(label)}</option>`;
        }

        $("f-customer-id").innerHTML = filterOpts;
        $("rec-pick-customer").innerHTML = modalOpts;
    }

    function renderDashboard() {
        const list = filteredRecords();
        const allRecs = activeRecords();
        const allCusts = activeCustomers();
        const ym = currentYearMonth();

        let totalCents = 0;
        let paidCents = 0;
        let unpaidCents = 0;
        let compCount = 0;
        let persCount = 0;
        let monthCents = 0;
        const custSet = new Set();

        for (const r of list) {
            const c = Number(r.unit_price_cents || 0);
            totalCents += c;
            if (r.payment_status === "unpaid") unpaidCents += c;
            else paidCents += c;

            if (r.customer_type === "company") compCount++;
            else persCount++;

            if (r.customer_id) custSet.add(r.customer_id);
            if (String(r.repair_date || "").startsWith(ym)) {
                monthCents += c;
            }
        }

        $("kpi-count").textContent = String(list.length);
        $("kpi-count-sub").textContent = `公司 ${compCount} 单 · 个人 ${persCount} 单`;
        $("kpi-total").textContent = `¥${formatCents(totalCents)}`;
        $("kpi-month-sub").textContent = `其中本月 ¥${formatCents(monthCents)}`;
        $("kpi-unpaid").textContent = `¥${formatCents(unpaidCents)}`;
        $("kpi-paid-sub").textContent = `已结清 ¥${formatCents(paidCents)}（点击筛选待结）`;
        $("kpi-customers").textContent = String(custSet.size);
        $("kpi-customers-sub").textContent = `客户库共 ${allCusts.length} 位档案`;

        // 更新快捷胶囊高亮
        document.querySelectorAll("[data-qtype]").forEach((btn) => {
            btn.classList.toggle("active", btn.getAttribute("data-qtype") === state.filter.customer_type);
        });
        document.querySelectorAll("[data-qdate]").forEach((btn) => {
            btn.classList.toggle("active", btn.getAttribute("data-qdate") === state.filter.quick_date_tag);
        });
        $("pill-unpaid").classList.toggle("active", state.filter.unpaid_only);

        const tbody = $("records-tbody");
        const emptyBox = $("empty-state-box");

        if (list.length === 0) {
            tbody.innerHTML = "";
            emptyBox.hidden = false;
            if (allRecs.length === 0) {
                $("empty-title").textContent = "当前还没有维修记录";
                $("empty-desc").textContent = "您可以配置 WebDAV 直接读取安卓 App 同步的数据，或者一键导入示例数据体验检索与对账功能。";
            } else {
                $("empty-title").textContent = "没有符合当前筛选条件的维修记录";
                $("empty-desc").textContent = "请尝试调整手机号、客户姓名、公司名称或维修日期区间。";
            }
        } else {
            emptyBox.hidden = true;
            let rowsHtml = "";
            for (const r of list) {
                const isComp = r.customer_type === "company";
                const typeBadge = isComp
                    ? `<span class="badge badge-company">🏢 公司</span>`
                    : `<span class="badge badge-personal">🏠 个人</span>`;

                const primaryTitle = isComp
                    ? (r.company_name || r.customer_name || "公司客户")
                    : (r.customer_name || r.company_name || "个人客户");
                const secondarySub = isComp && r.company_name && r.customer_name
                    ? `<div class="cust-cell-sub">联系人：${esc(r.customer_name)}</div>`
                    : (!isComp && r.company_name ? `<div class="cust-cell-sub">${esc(r.company_name)}</div>` : "");

                const roomHtml = r.room_number
                    ? `<span class="badge badge-room">${esc(r.room_number)}</span>`
                    : `<span style="color:#cbd5e1">—</span>`;

                const payCls = r.payment_status === "unpaid" ? "status-pill unpaid" : "status-pill paid";
                const payTxt = r.payment_status === "unpaid" ? "待结账" : "已结清";
                const fmtTs = (ms) => ms > 0 ? new Date(ms).toLocaleString("zh-CN", { hour12: false }).slice(0, 16) : "—";
                const tsSub = `<div class="cust-cell-sub" style="font-size:11px;color:#94a3b8;margin-top:3px;">填写 ${fmtTs(r.created_at)}${r.updated_at > (r.created_at || 0) + 1000 ? " · 修改 " + fmtTs(r.updated_at) : ""}</div>`;

                rowsHtml += `
                    <tr>
                        <td style="font-variant-numeric: tabular-nums; font-weight: 600;">${esc(r.repair_date)}</td>
                        <td>${typeBadge}</td>
                        <td>
                            <div class="cust-cell-main" data-act="filter-cust" data-cid="${esc(r.customer_id)}" title="点击只看该客户的全部维修记录">
                                ${esc(primaryTitle)}
                            </div>
                            ${secondarySub}
                        </td>
                        <td style="font-variant-numeric: tabular-nums;">${esc(r.customer_phone || "—")}</td>
                        <td>${roomHtml}</td>
                        <td><div style="font-weight: 600;">${esc(r.repair_content)}</div>${tsSub}</td>
                        <td class="price-cell">¥${formatCents(r.unit_price_cents)}</td>
                        <td style="text-align: center;">
                            <button class="${payCls}" data-act="toggle-pay" data-id="${esc(r.id)}" title="点击切换已结清/待结账">
                                ${payTxt}
                            </button>
                        </td>
                        <td style="color: #475569;">${esc(r.notes || "")}</td>
                        <td class="no-print">
                            <div class="row-btns">
                                <button class="row-btn" data-act="repeat-rec" data-id="${esc(r.id)}" title="复用该客户再记一笔">+再记</button>
                                <button class="row-btn" data-act="edit-rec" data-id="${esc(r.id)}">编辑</button>
                                <button class="row-btn danger" data-act="del-rec" data-id="${esc(r.id)}">删除</button>
                            </div>
                        </td>
                    </tr>
                `;
            }
            tbody.innerHTML = rowsHtml;
        }

        $("table-summary-left").textContent = `共筛选出 ${list.length} 条维修记录（总库共 ${allRecs.length} 条）`;
        $("table-summary-right").innerHTML =
            `已结清 ¥${formatCents(paidCents)} &nbsp;|&nbsp; 待结账 <span style="color:#b45309;font-weight:700;">¥${formatCents(unpaidCents)}</span> &nbsp;|&nbsp; 合计金额：<strong>¥${formatCents(totalCents)}</strong>`;

        $("print-subtitle").textContent =
            `生成日期：${todayYmd()}  |  记录条数：${list.length} 单  |  合计金额：¥${formatCents(totalCents)} 元（其中待结账 ¥${formatCents(unpaidCents)} 元）`;
    }

    function renderCustomersView() {
        const kw = state.custSearch.trim().toLowerCase();
        const tp = state.custType;
        const recs = activeRecords();

        const custs = activeCustomers().filter((c) => {
            if (tp && c.customer_type !== tp) return false;
            if (!kw) return true;
            return (
                String(c.name || "").toLowerCase().includes(kw) ||
                String(c.phone || "").toLowerCase().includes(kw) ||
                String(c.company_name || "").toLowerCase().includes(kw) ||
                String(c.default_room || "").toLowerCase().includes(kw)
            );
        });

        const grid = $("customers-cards-grid");
        if (custs.length === 0) {
            grid.innerHTML = `<div class="empty-box" style="grid-column: 1/-1;"><h3>暂无匹配的客户档案</h3></div>`;
            return;
        }

        let html = "";
        for (const c of custs) {
            let count = 0;
            let total = 0;
            let unpaid = 0;
            for (const r of recs) {
                if (r.customer_id === c.id) {
                    count++;
                    total += Number(r.unit_price_cents || 0);
                    if (r.payment_status === "unpaid") unpaid += Number(r.unit_price_cents || 0);
                }
            }

            const badge = c.customer_type === "company"
                ? `<span class="badge badge-company">🏢 公司客户</span>`
                : `<span class="badge badge-personal">🏠 个人客户</span>`;

            const metaParts = [];
            if (c.phone) metaParts.push(`📞 ${esc(c.phone)}`);
            if (c.default_room) metaParts.push(`🚪 常用房间：${esc(c.default_room)}`);
            if (c.address) metaParts.push(`📍 ${esc(c.address)}`);

            html += `
                <article class="c-card">
                    <div class="c-card-top">
                        <div>
                            <div class="c-card-title">${esc(customerDisplayTitle(c))}</div>
                            <div class="c-card-meta">${metaParts.join(" · ") || "暂无补充联系方式"}</div>
                        </div>
                        ${badge}
                    </div>
                    <div class="c-card-stats">
                        <span>维修 <strong>${count}</strong> 次</span>
                        <span>累计 <strong>¥${formatCents(total)}</strong></span>
                        <span style="color:${unpaid > 0 ? "#b45309" : "#64748b"};">待结 <strong>¥${formatCents(unpaid)}</strong></span>
                    </div>
                    <div class="c-card-actions">
                        <button class="btn btn-sm btn-primary" data-cact="new-rec" data-cid="${esc(c.id)}">＋ 记维修</button>
                        <button class="btn btn-sm btn-outline" data-cact="view-recs" data-cid="${esc(c.id)}">📜 查看明细 (${count})</button>
                        <button class="btn btn-sm btn-outline" data-cact="edit-cust" data-cid="${esc(c.id)}">编辑</button>
                        <button class="btn btn-sm btn-ghost-danger" data-cact="del-cust" data-cid="${esc(c.id)}" style="margin-left:auto;">删除</button>
                    </div>
                </article>
            `;
        }
        grid.innerHTML = html;
    }

    function renderAll() {
        renderSyncStatus();
        renderCustomerSelects();
        renderDashboard();
        renderCustomersView();
    }

    function refreshMobileIframeIfOpen() {
        const drawer = $("phone-preview-drawer");
        const iframe = $("phone-iframe");
        if (!drawer.hidden && iframe && iframe.contentWindow) {
            iframe.contentWindow.location.reload();
        }
    }

    function switchView(viewName) {
        state.view = viewName;
        document.querySelectorAll(".tab-btn").forEach((b) => {
            b.classList.toggle("active", b.getAttribute("data-view") === viewName);
        });
        document.querySelectorAll(".view-panel").forEach((p) => {
            p.classList.toggle("active", p.id === `view-${viewName}`);
        });
    }

    function openRecordModal(prefill) {
        const p = prefill || {};
        state.editingRecordId = p.id || null;
        state.editingRecordCustomerType = p.customer_type || "company";

        $("modal-record-title").textContent = state.editingRecordId ? "编辑维修记录" : "新增维修记录";
        $("rec-pick-customer").value = p.customer_id || "";
        $("rec-company").value = p.company_name || "";
        $("rec-name").value = p.customer_name || "";
        $("rec-phone").value = p.customer_phone || "";
        $("rec-room").value = p.room_number || "";
        $("rec-date").value = p.repair_date || todayYmd();
        $("rec-content").value = p.repair_content || "";
        $("rec-price").value = p.unit_price_cents !== undefined ? formatCents(p.unit_price_cents) : "";
        $("rec-pay-status").value = p.payment_status || "paid";
        $("rec-notes").value = p.notes || "";

        document.querySelectorAll("[data-rec-ctype]").forEach((b) => {
            b.classList.toggle("active", b.getAttribute("data-rec-ctype") === state.editingRecordCustomerType);
        });
        $("modal-record").hidden = false;
    }

    function openCustomerModal(cust) {
        const c = cust || {};
        state.editingCustomerId = c.id || null;
        state.editingCustomerType = c.customer_type || "company";

        $("modal-customer-title").textContent = state.editingCustomerId ? "编辑客户档案" : "新建客户档案";
        $("cust-company").value = c.company_name || "";
        $("cust-name").value = c.name || "";
        $("cust-phone").value = c.phone || "";
        $("cust-room").value = c.default_room || "";
        $("cust-address").value = c.address || "";
        $("cust-notes").value = c.notes || "";

        document.querySelectorAll("[data-cust-ctype]").forEach((b) => {
            b.classList.toggle("active", b.getAttribute("data-cust-ctype") === state.editingCustomerType);
        });
        $("modal-customer").hidden = false;
    }

    function readWebDavForm() {
        return {
            server_url: $("wd-server-url").value.trim(),
            username: $("wd-username").value.trim(),
            password: $("wd-password").value,
            remote_dir: $("wd-remote-dir").value.trim() || "/RepairTracker/",
            auto_sync: $("wd-auto-sync").checked,
            max_backups: state.webdav.max_backups || 3,
            last_sync_at: state.webdav.last_sync_at,
            last_sync_message: state.webdav.last_sync_message,
        };
    }

    async function loadBootstrap() {
        try {
            const boot = await api("GET", "/api/bootstrap");
            state.vault = boot.vault;
            state.webdav = boot.webdav;
            renderAll();
        } catch (err) {
            toast(err.message, true);
        }
    }

    // ================= 绑定交互事件 =================
    function bindEvents() {
        document.querySelectorAll(".tab-btn").forEach((btn) => {
            btn.addEventListener("click", () => switchView(btn.getAttribute("data-view")));
        });

        document.querySelectorAll("[data-close-modal]").forEach((btn) => {
            btn.addEventListener("click", () => {
                $(btn.getAttribute("data-close-modal")).hidden = true;
            });
        });

        // 筛选输入事件
        const bindFilterInput = (id, key) => {
            $(id).addEventListener("input", (e) => {
                state.filter[key] = e.target.value;
                if (key === "repair_date" && e.target.value) {
                    state.filter.date_from = "";
                    state.filter.date_to = "";
                    state.filter.quick_date_tag = "";
                    $("f-date-from").value = "";
                    $("f-date-to").value = "";
                }
                if ((key === "date_from" || key === "date_to") && e.target.value) {
                    state.filter.repair_date = "";
                    state.filter.quick_date_tag = "";
                    $("f-exact-date").value = "";
                }
                renderDashboard();
            });
        };

        bindFilterInput("f-phone", "phone");
        bindFilterInput("f-name", "customer_name");
        bindFilterInput("f-company", "company_name");
        bindFilterInput("f-exact-date", "repair_date");
        bindFilterInput("f-date-from", "date_from");
        bindFilterInput("f-date-to", "date_to");
        bindFilterInput("f-keyword", "keyword");

        $("f-customer-id").addEventListener("change", (e) => {
            state.filter.customer_id = e.target.value;
            renderDashboard();
        });

        document.querySelectorAll("[data-qtype]").forEach((btn) => {
            btn.addEventListener("click", () => {
                state.filter.customer_type = btn.getAttribute("data-qtype");
                renderDashboard();
            });
        });

        document.querySelectorAll("[data-qdate]").forEach((btn) => {
            btn.addEventListener("click", () => {
                const tag = btn.getAttribute("data-qdate");
                if (state.filter.quick_date_tag === tag) {
                    state.filter.quick_date_tag = "";
                    state.filter.repair_date = "";
                    state.filter.date_from = "";
                    state.filter.date_to = "";
                } else {
                    state.filter.quick_date_tag = tag;
                    state.filter.repair_date = "";
                    if (tag === "today") {
                        state.filter.repair_date = todayYmd();
                        state.filter.date_from = "";
                        state.filter.date_to = "";
                    } else if (tag === "week") {
                        state.filter.date_from = offsetDaysYmd(-6);
                        state.filter.date_to = todayYmd();
                    } else if (tag === "month") {
                        state.filter.date_from = `${currentYearMonth()}-01`;
                        state.filter.date_to = todayYmd();
                    } else if (tag === "prev_month") {
                        const pm = prevMonthRange();
                        state.filter.date_from = pm.from;
                        state.filter.date_to = pm.to;
                    }
                }
                $("f-exact-date").value = state.filter.repair_date;
                $("f-date-from").value = state.filter.date_from;
                $("f-date-to").value = state.filter.date_to;
                renderDashboard();
            });
        });

        const toggleUnpaid = () => {
            state.filter.unpaid_only = !state.filter.unpaid_only;
            renderDashboard();
        };
        $("pill-unpaid").addEventListener("click", toggleUnpaid);
        $("kpi-unpaid-card").addEventListener("click", toggleUnpaid);

        $("btn-reset-filters").addEventListener("click", () => {
            state.filter = {
                customer_id: "",
                customer_type: "",
                phone: "",
                customer_name: "",
                company_name: "",
                repair_date: "",
                date_from: "",
                date_to: "",
                keyword: "",
                unpaid_only: false,
                quick_date_tag: "",
            };
            $("f-customer-id").value = "";
            $("f-phone").value = "";
            $("f-name").value = "";
            $("f-company").value = "";
            $("f-exact-date").value = "";
            $("f-date-from").value = "";
            $("f-date-to").value = "";
            $("f-keyword").value = "";
            renderDashboard();
        });

        // 表格行委托点击
        $("records-tbody").addEventListener("click", async (e) => {
            const target = e.target.closest("[data-act]");
            if (!target) return;
            const act = target.getAttribute("data-act");
            const id = target.getAttribute("data-id");

            if (act === "filter-cust") {
                const cid = target.getAttribute("data-cid");
                if (cid) {
                    state.filter.customer_id = cid;
                    $("f-customer-id").value = cid;
                    renderDashboard();
                }
            } else if (act === "toggle-pay") {
                try {
                    const boot = await api("POST", `/api/records/${id}/toggle-payment`);
                    state.vault = boot.vault;
                    state.webdav = boot.webdav;
                    renderAll();
                    refreshMobileIframeIfOpen();
                    toast("结算状态已更新");
                } catch (err) {
                    toast(err.message, true);
                }
            } else if (act === "edit-rec") {
                const rec = activeRecords().find((r) => r.id === id);
                if (rec) openRecordModal(rec);
            } else if (act === "repeat-rec") {
                const rec = activeRecords().find((r) => r.id === id);
                if (rec) {
                    openRecordModal({
                        customer_id: rec.customer_id,
                        customer_type: rec.customer_type,
                        company_name: rec.company_name,
                        customer_name: rec.customer_name,
                        customer_phone: rec.customer_phone,
                        room_number: rec.room_number,
                        repair_date: todayYmd(),
                        payment_status: "paid",
                    });
                }
            } else if (act === "del-rec") {
                if (!confirm("确定要删除这条维修记录吗？")) return;
                try {
                    const boot = await api("DELETE", `/api/records/${id}`);
                    state.vault = boot.vault;
                    state.webdav = boot.webdav;
                    renderAll();
                    refreshMobileIframeIfOpen();
                    toast("记录已删除");
                } catch (err) {
                    toast(err.message, true);
                }
            }
        });

        // 客户卡片委托点击
        $("customers-cards-grid").addEventListener("click", async (e) => {
            const btn = e.target.closest("[data-cact]");
            if (!btn) return;
            const act = btn.getAttribute("data-cact");
            const cid = btn.getAttribute("data-cid");
            const cust = activeCustomers().find((c) => c.id === cid);

            if (act === "new-rec" && cust) {
                openRecordModal({
                    customer_id: cust.id,
                    customer_type: cust.customer_type,
                    company_name: cust.company_name,
                    customer_name: cust.name,
                    customer_phone: cust.phone,
                    room_number: cust.default_room,
                    repair_date: todayYmd(),
                });
            } else if (act === "view-recs") {
                state.filter.customer_id = cid;
                $("f-customer-id").value = cid;
                switchView("records");
                renderDashboard();
            } else if (act === "edit-cust" && cust) {
                openCustomerModal(cust);
            } else if (act === "del-cust") {
                if (!confirm("确定删除该客户档案吗？（历史维修记录仍会保留）")) return;
                try {
                    await api("DELETE", `/api/customers/${cid}`);
                    await loadBootstrap();
                    refreshMobileIframeIfOpen();
                    toast("客户档案已删除");
                } catch (err) {
                    toast(err.message, true);
                }
            }
        });

        $("cust-filter-kw").addEventListener("input", (e) => {
            state.custSearch = e.target.value;
            renderCustomersView();
        });
        $("cust-filter-type").addEventListener("change", (e) => {
            state.custType = e.target.value;
            renderCustomersView();
        });

        // 新建与保存维修单
        $("btn-new-record").addEventListener("click", () => openRecordModal());

        document.querySelectorAll("[data-rec-ctype]").forEach((btn) => {
            btn.addEventListener("click", () => {
                state.editingRecordCustomerType = btn.getAttribute("data-rec-ctype");
                document.querySelectorAll("[data-rec-ctype]").forEach((b) => {
                    b.classList.toggle("active", b === btn);
                });
            });
        });

        $("rec-pick-customer").addEventListener("change", (e) => {
            const cid = e.target.value;
            if (!cid) return;
            const c = activeCustomers().find((x) => x.id === cid);
            if (c) {
                state.editingRecordCustomerType = c.customer_type;
                document.querySelectorAll("[data-rec-ctype]").forEach((b) => {
                    b.classList.toggle("active", b.getAttribute("data-rec-ctype") === c.customer_type);
                });
                $("rec-company").value = c.company_name || "";
                $("rec-name").value = c.name || "";
                $("rec-phone").value = c.phone || "";
                if (!$("rec-room").value.trim() && c.default_room) {
                    $("rec-room").value = c.default_room;
                }
            }
        });

        $("btn-save-record").addEventListener("click", async () => {
            const payload = {
                id: state.editingRecordId,
                customer_id: $("rec-pick-customer").value || null,
                customer_type: state.editingRecordCustomerType,
                company_name: $("rec-company").value.trim(),
                customer_name: $("rec-name").value.trim(),
                customer_phone: $("rec-phone").value.trim(),
                room_number: $("rec-room").value.trim(),
                repair_date: $("rec-date").value,
                repair_content: $("rec-content").value.trim(),
                unit_price_text: $("rec-price").value.trim() || "0",
                payment_status: $("rec-pay-status").value,
                notes: $("rec-notes").value.trim(),
            };
            try {
                const boot = await api("POST", "/api/records", payload);
                state.vault = boot.vault;
                state.webdav = boot.webdav;
                $("modal-record").hidden = true;
                renderAll();
                refreshMobileIframeIfOpen();
                toast("维修记录已保存");
            } catch (err) {
                toast(err.message, true);
            }
        });

        // 新建与保存客户
        $("btn-new-customer").addEventListener("click", () => openCustomerModal());

        document.querySelectorAll("[data-cust-ctype]").forEach((btn) => {
            btn.addEventListener("click", () => {
                state.editingCustomerType = btn.getAttribute("data-cust-ctype");
                document.querySelectorAll("[data-cust-ctype]").forEach((b) => {
                    b.classList.toggle("active", b === btn);
                });
            });
        });

        $("btn-save-customer").addEventListener("click", async () => {
            const payload = {
                id: state.editingCustomerId,
                customer_type: state.editingCustomerType,
                company_name: $("cust-company").value.trim(),
                name: $("cust-name").value.trim(),
                phone: $("cust-phone").value.trim(),
                default_room: $("cust-room").value.trim(),
                address: $("cust-address").value.trim(),
                notes: $("cust-notes").value.trim(),
            };
            try {
                await api("POST", "/api/customers", payload);
                $("modal-customer").hidden = true;
                await loadBootstrap();
                refreshMobileIframeIfOpen();
                toast("客户信息已保存");
            } catch (err) {
                toast(err.message, true);
            }
        });

        // WebDAV 操作
        document.querySelectorAll("[data-preset-url]").forEach((btn) => {
            btn.addEventListener("click", () => {
                $("wd-server-url").value = btn.getAttribute("data-preset-url");
            });
        });

        $("btn-wd-save").addEventListener("click", async () => {
            try {
                state.webdav = await api("POST", "/api/webdav/config", readWebDavForm());
                renderSyncStatus();
                toast("WebDAV 配置已保存");
            } catch (err) {
                toast(err.message, true);
            }
        });

        $("btn-wd-test").addEventListener("click", async () => {
            try {
                toast("正在测试 WebDAV 连接...");
                const msg = await api("POST", "/api/webdav/test", readWebDavForm());
                toast(msg);
            } catch (err) {
                toast(err.message, true);
            }
        });

        const doPullWebdav = async (useForm) => {
            const cfg = useForm ? readWebDavForm() : null;
            if (!useForm && !state.webdav.server_url) {
                switchView("webdav");
                toast("请先填写 WebDAV 服务器地址后再读取");
                return;
            }
            try {
                toast("正在从 WebDAV 读取同步数据...");
                const rep = await api("POST", "/api/webdav/pull", cfg);
                await loadBootstrap();
                refreshMobileIframeIfOpen();
                toast(rep.message);
            } catch (err) {
                toast(err.message, true);
            }
        };

        const doSyncWebdav = async (useForm) => {
            const cfg = useForm ? readWebDavForm() : null;
            if (!useForm && !state.webdav.server_url) {
                switchView("webdav");
                toast("请先填写 WebDAV 服务器地址后再同步");
                return;
            }
            try {
                toast("正在执行 WebDAV 双向合并同步...");
                const rep = await api("POST", "/api/webdav/sync", cfg);
                await loadBootstrap();
                refreshMobileIframeIfOpen();
                toast(rep.message);
            } catch (err) {
                toast(err.message, true);
            }
        };

        $("btn-pull-webdav").addEventListener("click", () => doPullWebdav(false));
        $("btn-wd-pull-now").addEventListener("click", () => doPullWebdav(true));
        $("btn-sync-webdav").addEventListener("click", () => doSyncWebdav(false));
        $("btn-wd-sync-now").addEventListener("click", () => doSyncWebdav(true));
        $("btn-empty-webdav").addEventListener("click", () => switchView("webdav"));

        // 导入本地 JSON 文件
        $("input-import-json").addEventListener("change", async (e) => {
            const file = e.target.files && e.target.files[0];
            if (!file) return;
            try {
                const text = await file.text();
                const parsed = JSON.parse(text);
                const boot = await api("POST", "/api/vault/import", parsed);
                state.vault = boot.vault;
                state.webdav = boot.webdav;
                renderAll();
                refreshMobileIframeIfOpen();
                toast(`成功加载数据文件：${file.name}`);
            } catch (err) {
                toast("解析 JSON 文件失败：" + err.message, true);
            } finally {
                e.target.value = "";
            }
        });

        // 示例数据、CSV导出、打印对账单
        $("btn-seed-demo").addEventListener("click", async () => {
            try {
                const boot = await api("POST", "/api/demo/seed", {});
                state.vault = boot.vault;
                state.webdav = boot.webdav;
                renderAll();
                refreshMobileIframeIfOpen();
                toast("已导入示例客户与维修记录！");
            } catch (err) {
                toast(err.message, true);
            }
        });

        $("btn-export-csv").addEventListener("click", async () => {
            const f = state.filter;
            const filterDto = {
                customer_id: f.customer_id || null,
                phone: f.phone || null,
                customer_name: f.customer_name || null,
                company_name: f.company_name || null,
                repair_date: f.repair_date || null,
                date_from: f.date_from || null,
                date_to: f.date_to || null,
                keyword: f.keyword || null,
                customer_type: f.customer_type || null,
                payment_status: f.unpaid_only ? "unpaid" : null,
            };
            try {
                const csvText = await api("POST", "/api/export/csv-text", filterDto);
                const blob = new Blob([csvText], { type: "text/csv;charset=utf-8;" });
                const url = URL.createObjectURL(blob);
                const a = document.createElement("a");
                a.href = url;
                a.download = `维修对账明细_${todayYmd()}.csv`;
                a.click();
                URL.revokeObjectURL(url);
                toast("已导出 CSV 对账单，可用 Excel 直接打开");
            } catch (err) {
                toast(err.message, true);
            }
        });

        $("btn-print-table").addEventListener("click", () => window.print());

        // 侧边安卓预览抽屉
        $("btn-toggle-phone-preview").addEventListener("click", () => {
            const drawer = $("phone-preview-drawer");
            const iframe = $("phone-iframe");
            drawer.hidden = !drawer.hidden;
            if (!drawer.hidden && iframe.src === "about:blank") {
                iframe.src = "/mobile/";
            } else if (!drawer.hidden) {
                refreshMobileIframeIfOpen();
            }
        });
        $("btn-close-phone-preview").addEventListener("click", () => {
            $("phone-preview-drawer").hidden = true;
        });
    }

    bindEvents();
    loadBootstrap();
})();
