# Mailrs 3.0.0 管理体系开发与发布计划

目标版本为 **3.0.0**。截至 2026-12-04，Web、Linux 工作区及两种后端的内部安装、升级和回滚已有验收记录，原生客户端仍在验收。生产当前运行 2.264.0。最近核对的 18 个公开稳定 2.x Release 均未附带自托管安装包，因此内部升级演练尚不能满足下文的公开套件升级条件。生产恢复材料还需由指定保管人验证。各项测试的提交和结果见「发布核对表」及其后的验收记录。

## 交付目标

一个人在同一浏览器里收邮件、管理两个域和退出管理台，三个动作各自使用正确的身份和会话。安装者可以在配置第一个域之前建管理员。SMTP、DNS 或整个 Web 服务中断时，安装者仍能在主机上恢复管理权。托管和自托管执行同一授权代码，同一套公开文档足以在一台新机器完成安装、升级、恢复和移交。

2.x 已有权限组、域约束、应用密码、邮箱会话、API 密钥和收件别名。2.264.2 候选的离线恢复码、原子消费和双因素验证有可复用的实现，但恢复包绑定邮箱地址与创建时间。2.x 基线中的 core-api may_send_as 允许 is_super 以任意地址发信。3.0 切换前须清点这两类隐式授权，以及所有旧管理凭据。升级输入包含在用的 2.x 数据，也包括曾激活过候选恢复包的安装。

## 身份、资源与默认权限

| 主体 | 标识与生命周期 | 默认授权 |
|---|---|---|
| 安装所有者 | 主机上的本地运维权限，支持记录保管人和移交历史 | 初始化、指定或恢复具名管理员、轮换恢复包 |
| 具名管理员 | 独立用户名、不可复用的主体 ID、自己的认证因素 | 实例角色管理配置与域委派；域角色只管理明确分配的域。一个人可负责多个域 |
| 邮箱用户 | 稳定用户 ID，邮箱 ID 独立，地址可改 | 个人邮箱及显式共享。登录使用主地址 |
| 服务身份 | 稳定服务 ID、凭据 ID、创建人、到期日与吊销状态 | 明确动作和目标资源。无默认管理权限；空授权集拒绝 |
| 别名 | 路由对象 ID、源地址、目标邮箱或组 | 收件投递。作为 From 发信须另有 send-as 授权 |

权限表达为主体、动作、资源范围、有效期。读取邮件元数据、阅读正文、导出、代发、重置密码、修改投递路由、读审计和授予角色分别建模。域委派同时约束读取和修改；批操作、搜索、计数、跨域组和嵌套资源均在服务端逐项裁决。跨域别名可以指向已批准的目标，但编辑者不能由此获得目标邮箱的读取权。授权者只能授出自己可委派的范围。删除并重建同名账户不继承旧会话、旧组和旧授权。

对外部员工通信，cawls 的服务凭据绑定中心邮箱；Ada 的别名负责收件，代发需要对相应地址显式授予 send-as。审计保留发起服务、凭据 ID、实际 From、目标邮箱和请求关联 ID。只有当中心提供可验证的员工身份时才把员工记录为已认证主体，其余情况作为中心声明的附加信息。

服务凭据通过 REST 授权后，响应头 `X-Request-ID` 返回服务器为本次请求生成的 UUID。消息中心可把它与自己的出站记录、响应正文中的 `message_id` 一同保存。安装审计中可按 `mail.send.service` 的目标消息 ID 找到记录；详情中的 `request_id`、`credential_id`、`grant_id`、`mailbox_id` 和 `from` 分别标识这次请求、凭据、邮箱授权、邮箱和实际发件人。该记录在进入发件队列前写入，最终投递结果另查队列或退信。

## 实施顺序与完成条件

| 工作包 | 依赖 | 主要落点与交付 | 退出证据 |
|---|---|---|---|
| 1. 入口和旧数据清单 | 无 | 对 webapi 路由、core RPC、MCP、协议认证和维护 CLI 列出调用身份、动作、资源、凭据类型。导出脱敏的旧角色、组、域、send-as、别名、密钥及空 scope 语义清单 | 每个入口有责任层与正反例；所有待转换凭据按类别计数 |
| 2. 主体与授权存储 | 1 | core-api 定义稳定 ID、动作和裁决契约；fastcore 与支持的 server 后端对齐。区分持久授权与临时挑战；持久层约束用户名唯一、引用有效、删除不复用，变更并发有版本检查 | 同一契约在两套后端通过；同时授权、撤销、重命名、删除重建、重启和备份恢复有测试 |
| 3. 初始化、所有权与恢复 | 2 | 统一 bootstrap CLI。限制本机管理通道，首次创建幂等；并发初始化最多一个胜者。复用候选恢复码的原子核销逻辑，绑定安装 ID、管理员 ID 和代次。准备、验证、激活、轮换、移交、遗失所有因素的主机救援均有文档与审计 | 在无邮件域、无 SMTP、无外部 DevOps 的空实例上完成初始化和恢复；旧包、跨实例包和已用码不能重放；中断轮换后仍有可用恢复路径 |
| 4. 管理员认证与会话 | 2、3 | 独立管理登录、退出与恢复入口，管理 cookie 独立命名与受众校验；统一 CSRF、来源检查、过期与重认证。实现 WebAuthn 注册、认证、第二把密钥登记、删除与恢复；支持 TOTP 和一次性备份码。管理员须完成因素登记后才能获得管理会话 | 邮箱会话访问管理 API 被拒；管理 cookie 访问用户邮件接口被拒；两种会话并存，单侧退出不影响另一侧；失去最后一个因素有可演练的救援路径 |
| 5. 协议与授权收口 | 2、4 | 移除 is_super 带来的隐式 send-as；Web、REST、SMTP submission、JMAP、IMAP、POP3、DAV、ManageSieve、MCP 逐一接入相应裁决。SMTP 接收别名仍按路由投递；身份令牌、应用密码、外部身份映射按受众分别处理 | Web/API 和协议有相同边界；管理员不能凭管理身份收取正文或代发；服务 key 越域失败；吊销后下次请求生效，长连接订阅关闭或重新授权 |
| 6. 撞库防护与人员恢复 | 3–5 | 来源、来源与账号组合、账号三个窗口分别计数。可信代理配置决定真实来源，IPv6 前缀归一化。分离邮件与管理登录挑战；先证明密码再触发通知，限制通知频率、防止账号枚举；普通用户优先使用自己的因素 | 共享出口上的旧手机仅触发组合限制；跨账号喷洒触发来源限制；分布式失败引发额外验证；邮件不可投递时管理员仍可恢复；检验计数并发、到期和存储故障 |
| 7. 管理台与审计 | 2、4、5 | /admin 下提供管理员、域委派、服务凭据、发件授权、临时正文访问、恢复状态和审计页面。危险操作要求近期认证，记录操作者、范围、原因和结果。正文访问限时、可撤销。日志不写正文、密码和明文凭据 | 每个可写页面均有授权、拒绝、撤销与审计对照用例；权限刚收回时后端立即拒绝；界面可解释拒绝原因；能从一封服务代发邮件追溯到授权和凭据 |
| 8. 客户端、迁移与发行 | 1–7 | 更新 OpenAPI、wire-contract、Web 和原生客户端的登录响应、身份显示和过期处理。分阶段迁移，完成下节演练；发布源码、镜像、升级指南、兼容矩阵和恢复手册 | 全新安装、真实旧版数据副本升级、恢复、移交及回滚全部有记录；发布产物可由公网用户在无内部基础设施的环境安装 |

### 管理界面契约

所有管理和设置内页共享父级布局。菜单、内容滚动容器、标题、可选说明、右侧主操作、工具栏和正文按固定顺序排列。表格、表单和卡片在同一内容边界内排版。加载、无权限、空列表和出错时保留同一页标题；窄屏允许动作换行，宽表在自身容器内滚动。权限变更前展示受影响的域、邮箱或服务及生效时间。一次性密钥只在创建流程展示，列表保留名称、前缀、权限和吊销操作。

逐页清单由管理路由和设置菜单导出，并加入详情页与新角色页。Chromium/WebKit 覆盖手机、普通桌面和宽屏，检验切页前后标题和正文边界、操作触达、键盘焦点、缩放、长翻译和右侧无溢出。除错误状态外，目录、凭据、审计和恢复页面还需使用有数据样本操作。固定截图与测量结果对应同一构建。

### 登录防护的初始参数与观测

沿用候选版的四个计数范围。全局十分钟内一百次失败时，临时限制陌生网络的新密码尝试，熟悉网络只豁免这一层。来源和组合重复触发时封禁时长倍增，最多二十四小时。以下时长为首次触发。单一来源在一小时内对五个不同的规范化登录名输错密码时，暂停该来源的新密码尝试一小时；同一来源与账号在十五分钟内失败五次，仅暂停这个组合三十分钟；单个账号跨来源在二十四小时内连续五次失败后，新密码登录要求额外验证。密码和额外验证均成功后清除账号挑战。失败计数只采用实际完成的密码校验，存储异常另记故障。登录名不存在、地址是别名、账号存在但密码错误的外部响应保持一致。明确主机受信代理列表，隔离演练验证伪造转发头无法改变计数归属。

已登记验证器的用户自行验证；未登记因素的邮箱用户通过管理员核实身份后取得短期、一次性、与尝试绑定的验证码。管理身份的恢复走独立通道。缓存失效时管理和敏感操作拒绝授权；正常 SMTP 入站投递独立运行。观测来源封禁数、组合限速数、挑战完成率、通知积压、撤权延迟和管理拒绝原因。上线前用脱敏历史失败分布回放初始阈值，记录共享出口受影响的正常用户数；调整阈值须附回放差异、配置版本和恢复旧参数的方法。

初始阈值已用生产登录历史回放。生产机先将邮箱和出口地址映射为临时编号，保留同一地址及网段关系。2026-10-27 至 12-02 共 37 个完整 UTC 日、8,029 条事件，各日存储溢出计数均为零。以前 30 日预热，11-26 至 12-02 测量。候选的默认参数下，3,236 条测量事件中有 32 次可核实的成功登录，预测拒绝 0 次、额外挑战 0 次。两个共享出口共有 5 个成功登录的不同邮箱，预测受影响 0 个。测量期排除 1,117 条，其中 1,066 条已被旧策略拒绝，无法判断密码是否正确。DAV/JMAP 的部分成功事件按天去重。结论限于这些可观察的历史登录，生产切换后仍须观察实际误拦和挑战完成率。复算入口为 `scripts/export-login-replay.py` 及 auth-guard 的 `replay-login-policy` 示例。

### 凭据保管与失效

开源默认支持由部署者选择 age 接收人并导出加密恢复包；本机受限文件和外部 SecretStore 共用同一密文格式。托管部署使用 DevOps SecretStore 保存密文，私钥由机主在独立设备保管。创建包后须验证读回和实际解密，才原子切换生效代次。恢复码只存校验值、逐次核销，界面只显示代次和剩余数。单实例管理员不能在 Web 上接管安装所有权。移交时由新保管人证明可解密，再撤销旧包和相关管理会话。恢复旧备份后须在开放管理登录前失效历史会话、轮换恢复材料，避免旧备份复活用过的恢复码。主机被完全控制属于安装信任边界，公开手册明确该前提。

## 迁移、回滚与上线

1. **盘点和备份。** 在旧版本的脱敏副本上运行只读预检，列出无归属资源、用户名冲突、跨域组、全权 key 和隐式代发。生成可重复的 ID 映射和逐项处置报告。备份 Maildir、实例配置及两处 Kevy 数据，在隔离环境还原并核对计数。公开发行同时验证支持的其他存储后端。
2. **并行写入和对账。** 先加新记录和索引。迁移支持中断、重跑及迁移期间的新增、改名、撤权。授权裁决在后台对照新旧结果，区分预期收窄和异常放宽。异常放宽为零且所有收窄有处理记录才能切换。旧版空 scope 或 super key 进入显式转换或轮换清单；不得把无界权限隐式映射进新模型。
3. **先建立第二条管理路径。** 主机操作员创建具名管理员，登记因素，在独立浏览器验证管理会话，再在隔离副本断开邮件服务完成恢复演练。验证普通收发和服务凭据，逐一处理真实依赖的 send-as，记录每项授权的责任人。
4. **切换入口和撤权。** 一次切换管理 API 的受众与裁决版本；新旧进程混跑期间只把管理流量送到支持新裁决的进程。撤销旧管理会话、旧管理 key 和邮箱 super 资格。保留符合权限的邮箱会话与客户端应用密码。生产用低权限账号和专用测试域验证跨域拒绝，用测试邮箱验证收发，再查审计记录。
5. **回滚演练。** 切换前允许停止迁移并继续旧服务。切换后优先回退到支持新权限模型的上一构建；紧急恢复 2.x 时先隔离管理入口、暂停授权写入，重放切换后的撤权和凭据吊销，核对投递水位再开放。不可用历史数据库整盘覆盖切换后的新邮件。演练中加入迁移中断、丢失验证器、队列仍在投递和回滚后旧令牌授权四个场景。
6. **正式交付。** 从同一提交生成版本、客户端契约、公开说明、镜像摘要和测试报告。日常托管发布沿用 direct-deploy。公开 3.0.0 GA 选择正式标签工作流作为唯一生产部署执行者；RC 标签先验证可下载套件，GA 前核对工作流的条件和目标。托管 2.264.0 ARM64 镜像按固定摘要演练升级；3.0.0 RC 和 GA 均须触发。公开套件矩阵以含镜像摘要的最新稳定 2.x 套件为基线，缺少基线时中止该次发布。3.0 的 RC 必须选择明确的旧版本和摘要，分别覆盖托管镜像与两种自托管套件的升级、恢复和回滚。现场核对 health 版本、两个 AOF replay、管理登录、授权拒绝、撤权、真实收发和后台队列；发布记录附责任人、时间、版本和回滚目标。

## 版本闸门与工作顺序

- **alpha** 完成工作包 1–3，公开 CLI 在全新环境能引导和救援，无隐含默认密码。留存身份模型、授权矩阵、状态转换测试和恢复演练记录。
- **beta** 完成工作包 4–7。测试使用两个域、两位管理员、一个跨域成员组、两个同名复建主体、一个服务和多个别名。每个敏感动作验证成功路径、越权拒绝、撤权后复用旧会话和审计结果；覆盖列表、详情、批操作和协议长连接。
- **RC** 完成工作包 8。用同一提交在 runner 跑 workspace 全量、双后端契约、Web 全套及逐页浏览器检查、移动客户端兼容测试；在基准专机检验登录、授权与投递性能。源码归档检查私有凭据、内部必需依赖和许可证，公布支持平台、配置样例、漏洞报告渠道与安全更新流程。外部人员只用公开材料完成冷安装与 2.x 升级。
- **GA** 只有当以下四项均在目标产物演示通过才发布：零邮箱初始化；邮件系统中断时恢复；域管理员直接调用 API 也不能跨域；撤销管理员权限后的下一次管理请求失败，同时个人手机仍可正常收信。另附密钥轮换、操作者移交及切换后回滚证据。

工作包由存储/core、认证与协议、Web/客户端、运维与发布四个职责面认领；工作包 1 完成后冻结动作及主体契约，客户端可据此使用固定样例开发。每包记录提交、未通过的用例和复验结果。任何未闭环项都留在 3.0.0 的发行清单内；缺少机主密钥只阻塞真实托管激活，开发与隔离演练使用临时保管人继续。正式日期由 RC 演练结果确定。

## 两轮复核记录（2026-12-03）

第一轮将八个包与当前工作树的实现入口对照。第二轮从旧凭据、并发、故障恢复和版本回退反推验收。下表记录设计修订与实施时必须实测的边界。2.264.2 恢复包与登录策略以候选提交 40cf6d558 为核对对象。管理路由清单以本次工作树为准，基线 HEAD 为 9f950d176，含尚未发布的工作区改动。

| 包 | 第一轮源码依据 | 第二轮修订与放行条件 |
|---|---|---|
| 1 | webapi 的 router.rs 将 REST、JMAP、DAV、MCP 分别挂载。route_permissions 按路径声明权限。session.rs 先校验 key 所有者索引和存活记录，再拒绝空 scope。 | 清单按 HTTP 方法拆分。同一权限名并不说明 GET 与 PUT 对目标资源的检查相同。统计空 scope、含 admin 和其他组合；每种受支持旧版单独验证空 scope 历史语义。损坏或无主的底层记录需单列。 |
| 2 | core-api 的 EffectivePermissionsResponse 使用地址，group 带可选域；session/legacy.rs 还维护按地址的旧会话索引。 | 同人可有管理和邮箱两个主体，分别建 ID。迁移映射使用源库记录身份与持久迁移账本；只靠地址或秒级创建时间无法可靠区分复建。跨库写入用持久待处理事件、幂等消费和水位对账，撤权写入后先拒绝，再刷新派生缓存。 |
| 3 | deploy/self-host/setup-admin.py 和 server/bootstrap_admin.rs 的引导依赖已有邮箱。候选 host.py 通过托管容器和本地服务检查 super。 | 自托管首位管理员的创建和恢复必须覆盖 fastcore 与 PostgreSQL 两种套件。Web/core 停机时使用持锁的离线维护流程，不能让第二个进程并发打开嵌入存储。并发引导、空安装、半途退出与保管人移交都需演练。 |
| 4 | session/csrf.rs、session/confirm.rs、session/grant.rs 提供来源验证、近期确认与存活检查，现有 Cargo.lock 未列入 WebAuthn 实现。 | 同源双 cookie 的请求按入口固定选择受众，显式拒绝冲突凭据；采用可撤销的独立管理会话和严格 CSRF 模式。WebAuthn 绑定持久用户句柄、RP ID、来源和短时一次性挑战。首次登记用主机单次引导凭据，避免“须先有管理会话才能登记第一因素”的循环。 |
| 5 | 2.x 基线中的 core-api may_send_as 同时接受自己的地址、显式代发、掩码和 super。MCP 有独立工具分类。session/grant.rs 当前约每二十秒重查长连接凭据，core 暂不可用时允许稍后再查。 | 迁移分别保留合法共享组、掩码和代发来源。普通别名只负责收件。管理写入逐请求检查，管理订阅在发送下一条敏感事件前检查权限版本，无法确认则暂停。分别验证普通邮箱长连接和服务 key，不能把 WebSocket 的实现推定到 IMAP 或 SMTP。 |
| 6 | 候选 auth-guard/src/login.rs 及 login/policy.rs 有全局窗口、熟悉网络、封禁上限和延时升级。 | 参数见上文。加一组多进程并发窗口边界、旧客户端重试和合法共享出口的对照用例。只有已核验的代理链能影响来源。管理恢复挑战的消费、会话签发和审计需能处理故障重试。 |
| 7 | 已有 SectionPage、权限组、邮件审计和可查看他人邮件的路由。当前管理入口的大门检查与处理函数内的确认、对象授权分层。 | UI 复用现有页面布局；角色行须能显示目标域、授权来源、到期和撤权效果。域管理员设置外部转发、修改组成员、重置他人因素、恢复邮箱均属敏感写入，单独验证目标与委派上限。正文临时访问须有原因、限时、范围和独立审计，审计写入失败时拒绝敏感操作。 |
| 8 | volume-backup.py 要求停用相关卷，恢复到新项目新卷。release-tag.sh 和 release.yml 已区分公开标签发布与日常托管部署。 | 备份需记录 DKIM、配置和数据库后端及版本。数据库切换演练保留后续邮件与吊销事实；旧二进制不能表达新权限时，保持旧管理入口隔离，用向前修复恢复服务。若恢复点后缺少独立可信的撤权账本，旧凭据一律重新登记。把 macOS 客户端也列入与 iOS、Android 并列的兼容检查。 |

### 已开始的工作包 1

- 管理 HTTP 基线在 [逐方法清单](management-3.0-admin-routes.tsv)。从仓库根目录执行 `python3 scripts/inventory-admin-routes.py` 可重新生成。首次盘点为 84 个路径、106 个显式 HTTP 操作，逐项比对路由注册、权限表和 OpenAPI。清单分别记录历史权限和 v3 实际挂载的管理范围。106 项中有 96 项要求实例范围，另外 10 项允许域管理员进入，由处理函数按域过滤列表、检查目标账号或限制别名地址。相同路径上的不同方法分别登记，例如域管理员可更新域内账号，删除账号则要求实例管理员。逐对象的运行验收另行记录。Axum 为 GET 自动提供的 HEAD 随对应读取权限验收。
- 对隔离副本已有的单个账号 agent-key 列表响应执行 `python3 deploy/self-host/inventory-agent-keys.py < account-keys.json`，输出三个互斥类别和总数。其他非空 scope 仅表示需要后续映射，不能据此授予权限。接口会略过损坏的底层记录，源存储对账由两种主机引导程序的 `inventory-agent-keys` 子命令执行，从标准输入读取同一隔离快照的完整账号目录，分别统计无邮箱的记录、缺索引、缺记录、多个索引指向相同记录、无效数据和旧索引。此工具不访问网络，也不输出账号、密钥名称、前缀、ID 或自定义 scope。
- Core RPC、MCP 和邮件协议命令清单见下节。工作包 1 还须补齐对象级正反例及不同旧版的原始存储计数比对。只有这批证据齐备后才冻结工作包 2 的契约。当前审查属于设计和源码复核，冷安装、切换、回滚和生产验收均须使用实际候选产物另行执行。

### 2026-12-03 实施核对

- [Core RPC 清单](management-3.0-core-routes.tsv)现列出 188 个方法与路径组合及两个后端的挂载情况，含旧账号身份回填与带身份导入。用 `bash scripts/check-core-parity.sh --inventory` 重建，包含共享探针和运维路由。挂载信息尚须与调用方身份和资源约束逐项对应。
- [邮件协议逐命令清单](management-3.0-mail-commands.tsv)记录 IMAP、POP3、ManageSieve 和 SMTP 的 71 个一级命令及其会话状态、目标资源和处理源码。其中 POP3 的 APOP、AUTH 是显式拒绝路径；IMAP UID 的七种子命令列在对应行。用 `python3 scripts/inventory-mail-commands.py` 对照解析器与分发代码重建。这份清单用于代码审查，各后端的运行验收另行记录。
- [MCP 清单](management-3.0-mcp-tools.tsv)按入口列出邮箱 MCP 的 86 项和独立管理 MCP 的 49 项，并注明凭据分类和处理函数位置（两个旧审计入口仅提示迁移）。`python3 scripts/inventory-mcp-tools.py` 比对实际组合的工具路由与权限分类表。Mock 类另有按命名空间、读操作和命名空间管理操作的限制，见 scopes.rs 的 scope_allows 与 mock_ns_tool_allowed。
- 3.0 开发分支已去除管理员的隐式代发，core-api 的 3 项权限测试和 receiver 的 9 项 SMTP 发件检查在 Linux runner 通过。JMAP 已接入有效代发授权，两项连接真实 fastcore 的 JMAP 客户端集成测试在 Linux runner 通过，覆盖普通邮箱的群组、掩码、跨账号和撤销场景。PostgreSQL 后端和升级样本仍待验证。

### 首位管理员初始化

开发分支提供 `python3 setup-admin.py --username operator`。两个 core 镜像中的引导命令都使用共享存储，以一次条件写入保存安装 ID、首位管理员 ID、规范用户名和创建时刻。ID 各取 128 位系统随机数。此记录是安装的起始事实，单独持有 ID 无法取得管理会话。旧版按邮箱提升权限的入口仍供 2.x 迁移演练使用，切换到 V3 管理认证时须关闭。

Linux runner 的空实例并发测试中，两组用户名共 8 个连接同时请求初始化，同名重复请求读回相同记录，另一组收到冲突。两个 core 的实际引导二进制也已通过远端验证：轮流连接同一个共享存储，再关闭并删除存储容器，挂回原卷启动新容器，两套引导程序都读回原来的安装和管理员 ID。复验脚本为 `scripts/test-installation-bootstrap.py`。后续验收还需覆盖首次因素登记、授权、管理员登录、所有权移交和丢失因素后的恢复。

### 首个管理员通行密钥

开发分支已接入主机签发、私有文件交接和 `/admin/enroll`。登记时校验配置的 HTTPS Origin，以安装时分配的管理员 ID 作为 WebAuthn user handle。共享存储为同一管理员维护单条最新版本记录。登记码摘要与注册挑战分别有十分钟和五分钟的存储期限，登记成功后持久保存已验证公钥。首次登记完成后，主机引导命令不能再登记或替换首个因素。注册入口不签发管理会话。

独立管理登录和退出已接入 WebAuthn。邮箱与管理凭据的 cookie、挑战和退出操作各自独立。管理会话的固定有效期为 30 分钟。具名实例管理员和域委派管理员均有独立身份。当前开发版的第二因素已通过 HTTP 验证，发行验收见下表。

### 发布核对表

#### 2026-12-07 生产上线核对

- **Release and deployment.** [v3.0.0](https://github.com/goliajp/mailrs/releases/tag/v3.0.0) was published at 10:24 JST. [Run 47646952377, attempt 2](https://github.com/goliajp/mailrs/actions/runs/47646952377/attempts/2) deployed commit `aa49f56fed4b92b1241775beb0e7df3aecd0fba1`. All eight t02 services were healthy and retained their named volumes and bind mounts. Public checks confirmed the matching Web bundle, Kevy health, mailbox readiness and client discovery.
- **Production snapshot.** The independently restored pre-cutover snapshot used the production network-backed alias store. Its 22 mailbox addresses and all 54 active source-to-target alias routes matched v3 production exactly. The earlier 40-row count came from the embedded store and was superseded by the network-backed comparison. The inventory found zero legacy aliases requiring review or with malformed records, nine keys with nonempty non-admin scopes, zero anomalous key records or indexes, and zero historical Web permission override documents. No identity backfill was run. Evidence: `devops/.dev/evidence/20261207-mailrs-v3-cutover/production-snapshot-counts.log` and `result.md`.
- **Existing credentials.** The same production `mail:send` key returned HTTP 200 for a controlled submission in the isolated 2.265.0 and 3.0.0 restores. The management request returned 403 and 401, respectively. See `devops/.dev/evidence/20261207-mailrs-v3-cutover/restricted-key.log`. A real legacy production IMAP/SMTP device password remains unverified because no controlled sample was available. [Release rehearsal 146323076123](https://github.com/goliajp/mailrs/actions/runs/47646952377/job/146323076123) verified an application password issued by 2.265.0 against both versions on the ARM64 Kevy path, along with alias delivery, mailbox-only protocol sign-in, and session revocation across rollback.

#### 2026-12-05 至 2026-12-06 发布准备记录

The next public upgrade baseline is 2.265.0. Candidate tag `v2.265.0-rc.2` points to `182402f0`; [release run 47516987099](https://github.com/goliajp/mailrs/actions/runs/47516987099) tracks the candidate images and installation kit. The RC skips the hosted deployment. For the stable tag, verify the candidate results and coordinate the production backup, rollback reference and change window before starting the workflow that upgrades t02.

The RC.2 Android job passed. Its Rust/Web runner exhausted its disk during workspace tests after Clippy passed. Candidate `v2.265.0-rc.3` at `2b7c731e` keeps the workspace checks, caches only Cargo sources, disables test and dev debug information and incremental compilation, and releases unused toolchain space on the hosted runner. [RC.3 release run](https://github.com/goliajp/mailrs/actions/runs/47533324608). DevOps confirmed the December 4 backup was transferred off-host and its checksum verified. They located its recorded age recipient and a corresponding keychain service entry. The named custodian, decryption challenge, version recovered from the archive and passkey sign-in on the restored installation remain unverified. The v3 administrator recovery kit has its own custody check. The stable deployment window remains open for scheduling after the rehearsal.

RC.3 passed the Rust workspace tests and Android release checks. The keyboard navigation check read the installation guide URL before Chromium finished navigating to the selected section. RC.4 at `1ecc4c005` waits for the selected URL after keyboard activation and checks that the selected link has focus. The full website suite passed 26 tests on lx64. [RC.4 release run](https://github.com/goliajp/mailrs/actions/runs/47561262286).

The v3 web tree at `15f83594e` passed static checks, 1,713 unit tests, and a production build. Its full Chromium and WebKit regression passed 400 cases, with three conditional skips. The refused-grant test supplies the WebAuthn capability only where the automation engine lacks it and still checks the HTTP 403 message. Real passkey registration was exercised separately with Chromium’s virtual authenticator. RC.4 passed both initial release jobs and moved to the two architecture builds.

RC.4 completed the release workflow and published the testable kit, checksums and image list. The native ARM64 Kevy job passed the upgrade from the pinned hosted 2.264.0 image and rollback. On December 6, a separate Linux AMD64 rehearsal downloaded the kit from the public Release URL, verified its checksum and image list, and deployed the pinned Kevy images. Web and core reported `2.265.0-rc.4` at `1ecc4c005`. Signed mail exchange, IMAP/POP3 and fresh-volume recovery passed, and the disposable test projects were removed. This rehearsal used test mailboxes. [Published candidate](https://github.com/goliajp/mailrs/releases/tag/v2.265.0-rc.4).

DevOps completed the December 5 production archive recovery early on December 6 on an isolated Tokyo ARM64 host. All four data sets were restored. Fastcore replay completed and each of the four populated shared-store shards reported a clean replay. The running Mailrs image reported 2.264.0 at the pinned ARM64 digest, and the shared store ran Kevy 7.0.0. A restored operator signed in and verified the account identity, then signed out. At 08:49 JST DevOps verified removal of the instance, root volume, security group and temporary key. This rehearsal established the rollback baseline for the stable 2.x release. The production cutover window and v3 recovery kit remain separate checks.

The stable `v2.265.0` tag at `e6c524a99` adds the GitHub `production` environment to the hosted deployment job. GitHub reports a required reviewer and admin bypass disabled. The release workflow can build and rehearse the kit before the production job is approved. Approve after confirming that the hourly certificate sync has completed and that the deployment fits before its next run. [Stable release run](https://github.com/goliajp/mailrs/actions/runs/47584929145).

The first 2.265.0 production deployment failed at 10:59 JST after replacing the application containers. The existing shared Kevy container had no `kevy-server` alias on the Compose network. Web and outbound sender restarted because they could not resolve that name, and public HTTP returned 502. DevOps reattached the shared Kevy endpoint at its original address, restored the service alias and restarted the two affected services with the existing data mounts. All eight containers were healthy. At 11:25:11 JST the incident operator verified resolution from fastcore and zero container restarts for Web, sender and Kevy. The operations incident record is `devops/.dev/incidents/20261206-mailrs-kevy-alias.md`. Public probes independently confirmed HTTP 200, the stable version and commit, and zero unresolved spool items. The second Actions attempt is awaiting production approval. Before the next major rollout, verify the live shared-store alias from the application network before replacing any running role.

The second 2.265.0 production attempt passed the hosted health check and stopped at Outlook and Thunderbird discovery on the mailbox domains. DevOps routed the exact discovery endpoints on golia.ai and golia.jp to the mail service. Independent verification using the stable tag passed for both mailbox domains, JMAP, CalDAV and CardDAV. Failed release jobs were queued again under the original run.

The third 2.265.0 attempt completed successfully and published the first stable 2.x kit with its checksums and image references. Tag `v3.0.0-rc.1` at `d3149b89` selects the stable kit for the public upgrade and rollback matrix. The v3 custodian independently completed a synthetic encryption and decryption test. Studio age 1.4.0 accepted the same verified age1pq recipient with the recovery tool’s encryption arguments. The production envelope requires the initialized v3 installation and owner IDs, and confirmation of a custodian passkey device remains pending.

On December 5, the installation tools and rehearsal at `3973f4448` passed the administrator enrollment check on separate empty Kevy and PostgreSQL installations using the `3.0.0-dev.deb67355` application image and its corresponding SQL core. In both runs, the original grant for a second instance administrator returned HTTP 403 immediately after reissue. The new grant completed passkey registration and sign-in in Chromium with a virtual authenticator. The founding administrator retained the same ID after offline recovery. Production enrollment with the custodian’s own authenticator remains open.

生产的 Web 目录通过 bind mount 提供。3.0.0 正式标签从已验证的生产 ARM64 镜像提取配套 Web 文件，服务端健康后先安装静态资源，再切换入口。公网须返回同一入口页、两个 service worker 和全部构建资源，才可宣布发布。此前流程仅在 Web 目录为空时从镜像复制，已有 2.x 页面会继续提供服务。隔离演练用生产 2.264.0 的镜像内容复现旧入口校验失败，换上 `3.0.0-dev.2d6cb5f3` 的前端后，经 HTTP 比对入口、两个 worker、127 个资源全部通过，已打开页使用的旧资源也保留。生产域名上的实际核验在 GA 部署后进行。

公开的 `v2.265.0-rc.1` 标签指向 `9f950d17`。其发布运行 46666845776 在 Android 本地化检查遇到硬编码的诈骗链接提示，后续镜像、套件和部署均跳过。2.x 候选提交 `182402f0` 移植了对应的三语言资源修复。在 mini 显式使用 JDK 27.0.1.1 后，607 条文案、Android lint 及 108 组共 649 项单测均通过，0 跳过。Release APK 和 AAB 构建成功；独立抽验 APK 与 AAB 派生的通用 APK，均通过网络策略、备份与设备迁移规则比对。此次使用本地构建版本码 1，证明的是 Android 发布步骤，尚无公开稳定安装包。

针对候选提交 `f27f1e13` 做了发布入口演练。远端 develop 为 `05ed4ad3`，是该候选的祖先；隔离导出的 develop 快进后，`scripts/release-tag.sh v3.0.0-rc.1 --dry-run` 返回成功，标签目标为同一完整提交。实际 develop 和标签均未改动。匿名拉取托管 2.264.0 的固定摘要，Docker 读出的 linux/arm64 镜像 ID 与生产记录一致。内部调度没有可用的原生 Linux ARM64 Docker runner，lx64 直接执行该镜像返回 exec format error；原生升级与回滚仍待执行。

提交 `deb67355` 的源码归档在无既有构建缓存、空 Docker 凭据配置的 Linux AMD64 容器环境构建了应用镜像，镜像 ID 为 `sha256:3b5edb7897c9af423f617ae2dfe706862d7fd46713a05ab5c5ae4f75d884f1e2`。同一归档的自托管安装包通过校验后，Kevy 完成了空安装、备份、新卷恢复及恢复后的邮件交换。恢复开始到验证邮箱为 71.66 秒，到确认签名收发为 82.63 秒；验收退出码为 0。同次构建的 PostgreSQL core 镜像 ID 为 `sha256:d05a337876c4038a488c26c148d51deae2a104a7665091355daa15d6c1ed10b1`。PostgreSQL 后端也完成空安装、备份和新卷恢复，66.24 秒验证原邮箱、二进制附件和 Web 会话，74.32 秒验证恢复后收发，退出码 0。两套镜像使用内部开发版本号，公开发布包和 ARM64 镜像另行核验。

iOS 候选在通知冷启动时曾先清空路由 ID，从而取消负责读取会话的异步任务。提交 `deb67355` 将消费通知移至读取结束，并保留读取期间到达的新通知。mini2 的模拟器连续五次由冷启动进入通知指定的会话，5 项通过，0 项失败，合计 33.32 秒。iPad 专用模拟器另行运行全部 12 项分栏界面用例，0 失败，耗时 190.59 秒。随后 mini2 的 iPhone 全量复验通过。Swift 测试 851 项通过，界面套件 157 项中 147 项通过、10 项跳过、0 项失败，耗时 2907.53 秒。

正式 macOS 目标 MailrsMac 在 mini2 的 GUI 会话完成常规测试。修正不同系统语言下的菜单定位、列宽和废纸篓测试后，12 项通过；另 1 项要求安装真实邮箱，由独立收发测试运行。测试提交为 `89c672e4`。真实邮箱联调随后使用 `232c40f0` 的 macOS 发送按钮标识，在中文界面完成了登录、重启后打开原会话、阅读 SMTP 来信和编辑发信。mini2 的 XCTest 实际执行 1 项，22.359 秒通过；Linux 独立 SMTP 对端确认收到该封邮件、验证 DKIM 签名并拒绝修改后的正文。服务端候选为 `3.0.0-dev.2d6cb5f3`，客户端通过本地回环地址经 SSH 隧道连接。

Android 16 模拟器在全新测试安装上实际添加 HTTPS 服务器、登录、打开收件箱中的测试邮件并从编辑器发送。JUnit 记录 1 项通过、0 跳过。独立 SMTP 对端验证了 Android 发出的邮件和 DKIM 签名，修改正文后的签名校验失败。服务端为 `3.0.0-dev.2d6cb5f3`，测试依赖修复在 `2bc911d5`。另在同一模拟器点击设置中的独立管理入口，观察完整 HTTPS URL 和系统默认浏览器进入前台，经 Android 系统返回键回到设置后仍能打开原收件箱。该项使用测试域名，JUnit 记录 1 项通过、0 跳过，提交为 `fb543c0a`。

托管管理员工具在隔离安装中使用生产 Compose 的 `fastcore` 服务名、网络存储地址和实际候选镜像完成了初始化与恢复。空安装读回后创建具名所有者，初次登记文件权限为 0600；用一次性保管人的 age 公钥加密恢复包，读回解密并激活后有八个可用码，核销一个后余七个，恢复登记文件权限为 0600。托管 Web 配置分别读回默认和自定义 HTTPS 管理来源。运行使用 `5f6683d0` 的工具和 `3.0.0-dev.2d6cb5f3` 镜像。本次演练的恢复包保存在临时加密文件中，生产保管人仍需独立验证。 另在生产 Compose 的 `pull_policy: always` 下复现了恢复工具强制拉取本地已有镜像而失败。提交 `0689ad0b` 对托管管理员命令使用本地镜像。远端用本机已有、远端仓库中不存在的实际候选标签，对照两种拉取策略，重新通过初始化、激活和单码核销，安装配置测试 30 项通过。

| 工作包 | 已核实的证据 | 正式发行前仍需取得的证据 |
|---|---|---|
| 1. 入口与旧数据 | 清单覆盖 106 个管理 HTTP 操作、188 个 core 操作、135 项 MCP 登记和 71 个邮件协议一级命令。跨库预检覆盖目标别名冲突、同址重建和旧凭据 | 在实际升级副本比对身份映射、存量凭据和冲突记录 |
| 2. 主体与授权 | 两种后端均已在隔离安装完成所有权移交和新卷恢复，恢复后的所有者 ID、授权审计和邮箱数据已核对 | 在正式镜像和公开 2.x 升级样本复验 |
| 3. 初始化与恢复 | 零邮箱初始化、双通行密钥交接、全因素遗失后的主机恢复已演练。托管布局已用本机镜像核销恢复码。DevOps SecretStore 已在隔离实例读回密文 | 生产保管人验证独立解密、登记通行密钥并确认保管责任 |
| 4. 管理会话 | 106 个管理 HTTP 操作均使用独立管理会话。邮件正文和原件按资源限时授权。iPhone 和 Android 已验证离开邮箱打开管理浏览器再返回 | 核对正式 macOS 客户端、真实管理域名及生产角色的访问 |
| 5. 协议与撤权 | 已验证正确旧密码不能登录收件别名，别名代发需要显式授权。已建立的 IMAP、POP3、ManageSieve 和 SMTP 连接在设备密码撤销后关闭，另一设备仍可用 | 在正式双后端镜像复验协议矩阵、服务代发和撤权 |
| 6. 撞库防护 | 共享存储客户端覆盖跨账号 IP 封禁、跨 IP 账号挑战和通知去重。8,029 条脱敏生产事件用于回放，测量期的 32 次可核实成功登录均未被预测误拦 | 最终安装包复验协议通知和长窗口，切换后核对真实误拦及挑战完成率 |
| 7. Web 与原生客户端 | 两种浏览器、三种宽度已核对 25 个服务器页和 15 个设置页。Web 完整回归 398 项通过、3 项跳过。iPhone、Android、独立 macapp 和正式 MailrsMac 已在隔离候选完成邮件收发 | 生产角色与键盘操作、Safari 实机成功登记通行密钥 |
| 8. 发布 | 两种后端的冻结开发镜像已完成冷安装、备份恢复、内部 2.x 升级与回滚，并与独立 SMTP 对端验证签名 | 公开稳定 2.x 套件、托管 ARM64 镜像升级、正式源码和镜像安装、正式标签、生产切换及健康检查 |

阅读页与 Web 验收。2026-12-04 在 `0ccabdff` 对应的 Web 源码上，生产构建通过，247 个单元测试文件共 1,713 项通过，Chromium 和 WebKit 完整回归 398 项通过、3 项跳过。阅读页用例覆盖正文含局部 Markdown 的 HTML 邮件、三种视图、标题层级、代码高亮、表格、链接、流程图、饼图，以及在 HTML 和 Markdown 中显示本封邮件的内嵌图片。新增管理登录字段后，持久化查询缓存版本已升至 35。这一轮测试使用隔离的浏览器和测试数据。

性能验收。冻结提交 `d34fdff9` 在 mini3 的 release 构建中通过 SMTP 协议 5 项、认证防护 4 项、外发队列 6 项和邮箱 8 项性能预算；测量期间 load1 峰值为 4.26，门限为 5。冻结提交 `6ca92274` 又在 mini3 上通过整套 release 性能检查，39 个套件共 140 项通过，零跳过，各套件采样的 load1 最高为 4.71，低于门限 5。完整登录另在 mini3 的隔离安装上测量。提交 `2ecaddfc` 使用独立的 webapi、fastcore 和网络 KeVy，导入 36,000 封测试邮件。预热后连续 20 次有效邮箱密码登录，P50 为 12.25 ms，P95 为 15.01 ms，登录测量期间 load1 峰值 2.08。Chromium 登录页 LCP 96 ms、CLS 0.0029；已登录首页 LCP 376 ms、CLS 0.0304；打开会话的 INP 16 ms、CLS 0。四项均通过。这是本机回环、单用户串行的测量，公网和并发访问需分别评估。

Linux 发布检查。远端在冻结提交 `8e2a20da` 上完成了管理接口清单比对、全工作区 Clippy（警告视为错误）、文档检查及默认功能的全工作区测试。退出码为 0；567 份 Rust 测试结果合计 6,748 项通过、0 项失败、11 项忽略。该轮未启用实验性 SPG 测试。对照至 `bf49b838`，此后的差异仅限原生客户端及其测试、文档。安装镜像、原生客户端与生产交接另行验收。

原生客户端验收。提交 `6fc3113c` 通过邮箱资料的可选字段 `management_console_url` 向三端提供管理员通行密钥使用的 HTTPS 登录地址。旧服务省略该字段时仍能读取邮箱资料。Android 管理接口的 401 和 macOS 已替换凭据的迟到 401 各有回归用例。发布时须分别记录三端测试和实际打开独立管理域名的结果，并核对切换身份后仍能收信。Android 16 模拟器的 SignInTotpTest 和 SessionRejectionTest 共 10 项通过，覆盖管理员验证码、恢复码及会话切换。macOS 的 ApiClientTests 共 7 项通过，包括已登录时另一次登录被拒、首次登录缺少域列表，以及管理员验证码的请求编码。Android 16 的两组后续用例覆盖角色限制和服务器选择，JUnit 记录全部 12 项通过、0 跳过。点击管理入口产生指向配置 HTTPS 地址的浏览器 Intent，返回设置后仍可打开原会话列表。Android 此项拦截 Intent 核对目标地址。以上客户端用例使用测试服务。macOS 的 KeychainTokenStore 套件在可访问系统钥匙串的测试宿主上实际运行了四项。保存并读回、覆盖、清除及迟到的 401 均通过；旧令牌遭拒时替换后的邮箱凭据仍可读，新令牌遭拒时凭据才被清除。三端连接正式发布候选的验收仍待完成。

macOS 在 mini2 上完成全套客户端测试，10 个套件的 34 项通过，xcodebuild 退出码为 0。会话列表从共用的接口响应样本读取参与人，并把最后一项的不透明游标用于下一页；旧响应缺少游标时仍支持按时间翻页。这里检查的是原生客户端和接口样本；正式域名的浏览器交接仍需单独实测。

macOS 需分别验收两个目标。独立的 `macapp` 在 mini 上完成 11 个测试套件，37 项通过，1 项安装联调因缺少隔离服务而跳过，xcodebuild 退出码 0。通过项包括不同服务器的钥匙串会话隔离，以及带认证的重定向必须保持协议、主机和端口。TestFlight 脚本使用的是 `ios/project.yml` 的 `MailrsMac`；它的 Release 配置已在提交 `36e9b54e` 完成未签名编译。发布验收还须核对该目标的界面与 SMTP 对端，独立客户端的测试计数仅适用于 `macapp`。

iPhone 退订回归已在 mini2 上完成五轮。此前失败的录屏显示 WebKit 首次测量改变了正文下方按钮的位置，服务端收到 0 次请求。按钮改在正文测量完成后出现；拒绝用例五次都收到一次请求、显示失败并保留重试入口，成功用例五次都只提交消息身份。Xcode 共执行 10 项，0 失败；全套 iOS 回归另计。

`macapp` 的安装联调已在独立一轮通过。mini 上的客户端经 HTTPS 登录冻结版本 `3.0.0-dev.2d6cb5f3`，重新打开钥匙串会话、读到 SMTP 对端投递的邮件，并向该对端发信。对端验证了收发地址、正文及 DKIM 签名。Xcode 执行 1 项，安装验收退出码 0。

iPhone 已通过冻结候选 `3.0.0-dev.2d6cb5f3` 的真实安装联调。测试从服务器选择器添加安装，以 HTTPS 登录，关闭并重新启动应用后恢复邮箱会话，打开 SMTP 投递的邮件并从编写页发信。独立 SMTP 对端核验了收发地址、正文和 DKIM 签名；修改正文后的签名不通过。界面测试 1 项通过，安装验收退出码 0。

iOS 模拟器已实际从已登录邮箱的设置页点开管理入口，确认 Safari 成为前台且显示配置的 `operator.example.test`，返回 Mailrs 后仍能打开原收件箱。该用例使用测试服务器与保留的测试域名。另有归档撤销、移入废纸篓后撤销和独立管理入口共 4 项回归通过。阅读页在 Chromium 和 WebKit 中分别输入两行文字，测量原生回复光标的像素位置，两项均通过。光标顶部低于上一行的墨迹，中心与本行文字墨迹中心的偏差小于 4 个 CSS 像素。这些结果未覆盖真机管理通行密钥登记。

KeVy 与 PostgreSQL 开发镜像回滚均已于 2026-12-04 复验。从 `2.265.0-dev.9f950d17` 升级到 `3.0.0-dev.dd26ef09` 后，旧快照在隔离的新卷恢复。快照之后收到的邮件按原字节重新入箱，二次恢复后仍只有一封，核对了持久标记和 IMAP INTERNALDATE。快照之后撤销的会话仍返回 401；外部 SMTP 接收端确认已投递的邮件没有重发，也收到了回滚后新发的 DKIM 签名回复。PostgreSQL 回滚后由旧 core 打开原 SQL schema 75，逻辑恢复也核对了邮箱和邮件清单。两组均以状态 0 结束；公开 2.x 稳定套件和最终 3.0.0 发布制品仍待独立验证。

所有权恢复演练。2026-12-04 在冻结镜像 `0e4d1236` 和更新的浏览器验收脚本上，KeVy 与 PostgreSQL 全新安装均完成所有权移交。浏览器刷新后读回待接收记录；继任者用自己的通行密钥和加密恢复包的证明接收所有权。丢失通行密钥和验证器后，继任者用新恢复包重新登记，管理员 ID 保持一致。两种安装随后均通过邮件端口和运行镜像检查。KeVy 还完成了在新卷的恢复，核对了含二进制附件的邮件、Web 会话以及新收发。PostgreSQL 的一次复测在保存邮箱时记录到 Chromium 的 `net::ERR_NETWORK_CHANGED`。在同一组镜像上将管理浏览器和临时 HTTPS 代理放入该安装的 Web 容器网络命名空间后，PostgreSQL 管理与冷恢复演练退出码为 0。复核了恢复后的所有者 ID、审计记录、旧服务凭据失效、带二进制附件的 IMAP 邮件、原 Web 会话及恢复后的新邮件与 DKIM 签名回信。该样本从恢复开始到验证邮箱为 74.70 秒，到验证新收发为 79.94 秒。此结果对应 `0e4d1236` 镜像；后续设备撤销变更及正式发行包仍按各自构建单独验收。

Chromium 已验证浏览器创建并序列化通行密钥。WebKit 已验证错误登记码的反馈。虚拟认证器用例依赖 Chromium 调试协议，WebKit 跳过该项，Safari 上成功登记仍待验证。

提交 `7b3559e84` 修复登记码并发核销。旧实现曾在 8 个连接中返回两个成功结果。新实现用单调版本号提交每次因素变更；存储拒绝相同版本的第二次提交。Kevy 7.0 的 8 轮复测均通过，每轮分别验证初始化、登记码争用、最终公钥争用和陈旧凭据快照。Redis 7.4 和 Valkey 9.0 各通过同组测试。软件认证器 HTTP 测试在修复后重新通过，覆盖首次登记、独立管理登录、错误来源及两种会话的双向退出。

别名回归用例 `receive_only_aliases` 在该提交对应的构建上通过。别名继续投向目标邮箱；即使导入数据中残留同名账号或应用密码，Web 密码登录和 DAV 应用密码认证均被拒绝。既有邮箱会话在该地址成为显式别名后也被拒绝。该用例使用 fastcore；各协议与 PostgreSQL 的发布矩阵仍须分别验收。

### 管理操作迁移：域名

首批切换的是原地址上的四个操作：列域名、添加、删除和检查 DNS。它们通过独立管理会话读取安装及创始管理员记录。写请求校验 HTTPS Origin、管理 CSRF 以及十分钟内的通行密钥认证。管理页通过同一目录响应取得 MX 提示所用主机名，在没有任何邮箱的安装上也可以使用。认证过期时由操作者重新确认提交，客户端不会自动重放写请求。

这四项属于创始管理员的实例权限。剩余 102 个管理 HTTP 操作、MCP 域名工具的授权迁移、跨域委派和两种后端的完整对照测试继续保留在上线验收中。域名页面可以在这一阶段单独验证，整套权限的发布条件仍见上表。

提交 `e22c51fd6` 的远端验收：Web 生产构建和 245 个测试文件中的 1698 项用例通过。Chromium 与 WebKit 的布局及域名操作套件共 12 项通过，覆盖两个宽度下逐页核对 20 个服务器页和 15 个设置页，以及三个宽度下连续切换目录页。两种浏览器也通过无邮箱环境的独立域名页添加操作。浏览器检查使用接口样本；Linux HTTP 集成另外验证实际创始管理员登记与登录、目录增删、两条审计事实中的管理员 ID、邮箱凭据的拒绝、来源与 CSRF、十分钟后读写权限的区别。MCP 的域名列表已改读与 REST 相同的 core 目录，MCP/REST 别名对照回归通过。

### 别名创建与域名停用

通过 REST 或 MCP 创建别名前，服务先核对源地址的域名。域名须出现在托管目录或启动配置中。未知域返回可操作的错误，域名和别名均无新增记录。测试覆盖对未知域的 catch-all 请求、启动配置中的域、实际别名解析、掩码地址冲突以及旧别名凭据登录拒绝。该变更提交为 `9c3c401b0`，Web 生产构建及 1699 项前端测试已通过。

SQL schema 76 将托管状态和域名外键记录分开。升级时保留现有托管域；运维移除一个域时，core 停止将它列入动态收信目录，账号、别名、权限组、邮件组和原有邮件继续保留。启动配置仍可独立指定该域。首次验证在 PostgreSQL 18 和嵌入式 spg 上各通过 5 项 schema 测试，包含 75 版样本升级、停用、再次停用、恢复及重复添加。生产前仍需对托管实例的完整旧版副本演练升级和回滚。

发布工作流已通过 actionlint。远端用四组发布目录样本执行工作流中的实际选择脚本，覆盖 3.0 RC 选择多个 2.x 版本中的最新版、3.0 GA 缺少 2.x 基线中止、基线完整时继续，以及旧发布流程的首次发版。这些检查验证放行条件；实际套件的升级和回滚仍须在目标构建演练。

提交 `0d9f3356b` 的 PostgreSQL 服务端库整套 132 项通过。嵌入式 spg 构建的域名停用升级测试也通过，但并行执行全部 153 项时出现异常的大内存分配并退出，保留为未通过项，单独定位原因。`2985217af` 修正邮件正文的 CID 图片取件地址，使用实际附件字节；生产构建和 245 个文件的 1700 项前端测试通过。

### 旧凭据盘点与管理会话撤销

两个引导程序均提供只读的 `inventory-agent-keys`。远端 Kevy 实例上的同一快照连续扫描两次得到相同计数，覆盖无邮箱的持有人、缺少索引、悬空和重复的索引、早期明文索引、异常记录及三类权限。测试断言完整 JSON，输出中没有地址或密钥标识。这是迁移工具的验收；托管实例仍须在其快照上运行。

管理台和主机命令 `revoke-sessions USERNAME` 均可撤销创始管理员的所有管理会话。在共享存储中更新通行密钥记录的会话代次，同一更新也使已开始的登录挑战失效。真实 HTTP 与软件认证器已验证两个设备的会话同时撤销、在途挑战失效、随后重新登录、普通邮箱继续使用、来源和 CSRF 拒绝及超出绝对有效期的记录。管理会话最长 30 分钟，即使仅恢复数据、丢失存储 TTL，读取和修改也会拒绝过期记录。

管理台的全设备退出操作已通过 Chromium 和 WebKit 共 6 项检查，分别验证主动撤销成功、会话过期与最近认证过期。两种过期都引导重新登录，并要求操作者再次确认。该前端构建通过 1700 项单元测试。

spg 的异常分配已定位到文件夹状态查询。协议层使用完整 UID 范围读取文件夹，SQL 将其作为数字 LIMIT 交给嵌入式执行器，执行器按上限预留行空间。省略全量查询的 LIMIT 后，原失败场景在 PostgreSQL 和 spg 各通过一次。随后 spg 的服务端库测试跑到结束（151/153）；附件索引两个 worker 的排队计数，以及较大已发邮件在调试构建中的 30 秒请求超时仍待处理。两项都曾单独复现；未将放宽超时或省略用例计作通过。

大邮件场景的 CPU 采样在 spg 7.40.11 的调试构建中记录到 `[u16]::slice_contains` 累计 43.3 CPU 秒，占测试总 CPU 的 48.6%。源码核对定位到全文检索为重复词查重位置的线性扫描。已检查 crates.io 发布的 9.1.0，它也保留该扫描；上游工作树的词位上限尚未包含在这一发布包内。未升级依赖。Mailrs 的 header_words、body_words 与附件 words 仅用于单词存在性判断，可以在存储前合并重复词；用于相关性排序的 search_vector 仍需保持权重和位置。该优化和附件任务按修订号认领进度的变更继续接受相同回归用例检查。

v3 发布工作流的两种公开套件在全新安装上运行 `scripts/test-self-host.py --check-management`。检查在创建测试邮箱之前从 core 读取账号目录、执行归档里的主机引导工具，再通过 HTTPS 让 Chromium 软件认证器完成登记和登录。随后读取管理域名目录，验证邮箱接口仍拒绝，撤销管理会话并再次核对账号目录为空。发布归档已在 runner 验证包含该浏览器脚本和旧密钥盘点工具，盘点工具的输入和输出已直接用归档副本测试。候选镜像上的完整冷装结果仍待取得。

### 遗失首把通行密钥的主机恢复

两种 core 的主机引导程序均接入 `recover USERNAME`。自托管操作员用 `setup-admin.py --recover USERNAME --enrollment-file 新路径` 生成一次性登记材料。工具先将新文件以 0600 落盘，再通过标准输入交给引导程序。替换已登记因素时使用修订号检查，保留原管理员 ID。主机须能访问安装的共享状态存储。恢复包托管、所有权移交和从旧备份恢复仍分别验收。

发布演练入口复核发现浏览器检查函数只在另一个场景中局部导入。已修正导入，并在自托管套件中验证两次浏览器调用、停机、主机恢复、重启和账号目录复查的调用顺序。远端完整自托管配置套件通过 27/27，包含归档工具只在指定路径写入凭据、凭据先落盘再调用主机命令，以及拒绝覆盖已存在的文件。真实 HTTP 下旧会话、旧挑战、旧认证器和新认证器的验证，以及公开套件在停 Web、SMTP 和 core 后执行主机救援并重启的演练，分别记录结果；配置套件通过不代表这两项通过。

域名页在初次打开时或写操作前发现管理会话过期，均进入通行密钥重认证流程，完成认证后返回域名页。Chromium 与 WebKit 共四项验证通过，覆盖上述两种入口，并确认已过期的写操作没有到达修改接口。生产前端构建和 1700 项前端测试通过。公开套件演练也已加入实际通行密钥认证成功后返回域名页的检查，仍须在候选镜像上执行。

邮箱 UID 窗口的排序、偏移和上限用例在 PostgreSQL 和 spg 各通过一次。spg 上的全文索引词去重局部测试通过。附件回填的修订号更新仍未通过双 worker 验证：至少一次出现两个 worker 均返回成功，但队列中缺少目标消息。继续保留发布阻塞。

主机恢复的真实 HTTP 与软件认证器集成测试通过（14.60 秒），覆盖错误请求保留旧会话、恢复后旧会话及在途挑战失效、旧认证器失去管理访问，以及同一管理员 ID 使用替换认证器登录。该结果来自隔离的 HTTP 实例；公开套件的停机和重启演练单独验收。

spg 的两套 core 客户端契约完整运行通过（101.38 秒），其中包含先前 30 秒请求超时的大邮件操作；请求时限与邮件尺寸保持原值。词项去重局部测试也通过。附件队列的旧候选在五次独立运行中两次通过、三次缺少队列项，因此另行验证嵌入式 catalog 的回填并发。

嵌入式 catalog 由一个 core 进程持有。该进程对同一实例的回填批次与暂停、恢复命令加互斥保护，两种 SQL 后端都在同一事务内校验修订号、插入队列项并发布进度。相同双 worker 用例在新的 spg 构建连续五次通过，均验证暂停、恢复、只入队一次及最终抽取。完整服务端套件另行记录。

包含回填互斥修正与大邮件索引优化的 spg 服务端库完整套件已通过 153/153。

具名管理员已接入主机引导、通行密钥登记、登录、访问域名目录及撤销自己的全部会话。隔离 HTTP 实例上已验证两位管理员的主体 ID 不同、重复配置同一名字返回原 ID、各用自己的通行密钥、撤销第二位管理员的会话后首位仍能访问，管理身份无法访问邮箱。此次验收的角色为实例管理员。域委派、角色修改、删除重建与所有权移交仍待验收。自托管脚本新增的具名管理员创建、私有登记文件和参数传递已包含在 28/28 通过的配置套件。

与 spg 153/153 对照的 PostgreSQL 服务端库完整回归已通过 132/132。管理员目录接入新的管理会话接口和共享服务器菜单，邮箱超级管理员自身的邮箱权限不会让这个新目录出现在邮箱权限菜单中。主机退任命令以已审阅的用户名和不可复用 ID 为条件，另有真实认证器用例检查同名重建、陈旧退任请求和旧会话；退任及页面的最终验收结果单独记录。

具名管理员目录、邮箱权限菜单及重认证跳转的前端生产构建通过；245 个测试文件共 1701 项通过，Chromium/WebKit 共六项浏览器检查通过。公开套件的冷装脚本还会核对恢复前后的创始管理员 ID、实测管理目录中的两位独立身份，并从容器入口按 ID 退任第二位管理员。配置与演练编排套件通过 28/28。

主机按用户名与稳定 ID 退任及同名重建的真实 HTTP 验收通过。旧会话、重建前在途的挑战、携带旧 ID 的退任命令均无法作用于新主体，原创始管理员保持可用。

实例管理员可从共享管理目录委派一个或多个已托管域。后台以单个目录记录发布新主体及其范围，发布前准备一个十分钟、只可核销一次的登记码。重名或无效域无法覆盖原身份；会话每次请求重读授权。真实 HTTP 测试已覆盖两个获准域、一个未获准域、缺少 CSRF 证明的请求、用户名重复、域管理员读取实例级目录及变更托管域被拒、撤销自己全部会话后实例管理员仍可用。前端生产构建、1701 项单元测试及 Chromium/WebKit 八项浏览器测试通过。DNS 报告对超出委派范围的 DKIM 签名配置另做隔离。此阶段涵盖域名目录及 DNS 检查；账号、别名和跨协议权限继续逐入口验收。

域委派修改已通过真实 HTTP 并发验证：同一目录版本的两次提交恰有一次成功，旧版本返回 409。清空最后一个域后，既有会话下一次请求读到空范围，原 DNS 检查返回 403。实例管理员在管理目录可直接编辑授权，前端生产构建通过，245 个文件内的 1701 项测试通过。Chromium 和 WebKit 共十项管理页面用例通过，覆盖冲突提示、重新读取授权与移除最后一个域。冷安装与升级回滚另行验收。

### 托管升级镜像与公开升级基线的实查

2026-12-03 对生产做只读核验。健康接口返回 healthy、2.264.0，Web API 容器实际使用的 ARM64 镜像 ID 为 `sha256:2ae877904ee8c3b727711b5fffc77774f097dc8aeab972fd5d90b06e10bcb743`。公开注册表的 OCI manifest `ghcr.io/goliajp/mailrs@sha256:16138107431eb1ebdb4c554f86f5cc0a78a7e7a7cf306d9ffaca4d50b4e5e356` 引用完全相同的 config digest。此 manifest 可以固定托管升级的源镜像。升级和回滚仍需要在保有旧数据的隔离实例执行。

对 goliajp/mailrs 的 GitHub Releases 做全量分页核对，18 个已发布、非预发布的 v2 标签中，没有一个同时提供自托管压缩包、校验和与镜像清单。公开 2.x 套件升级矩阵目前缺失发行输入。准备可核实的旧版套件、固定两种后端镜像并实际演练后才能放行。托管实例的 ARM64 镜像只能证明该实例的升级来源。

Kevy 7.0 隔离实例通过管理员目录故障测试。故意把审计列表恢复成错误类型后，创建、调整域委派和退任三种操作均返回错误，原主体及授权版本保持一致。修复列表后重试成功，列表恰有三条相应事实。旧开发版本的具名管理员导入后保留原 ID，退任不会在下次读取时从旧目录复活。目录与审计列表共用分片；测试同时覆盖首位管理员并发初始化和登记码唯一核销（3/3）。

别名协议矩阵已在远端通过。两套目录均创建保留有效密码的旧账号，再把其地址作为另一个邮箱的收件别名。客户端使用正确旧密码，通过 IMAP LOGIN、IMAP AUTHENTICATE PLAIN、POP3 USER/PASS 和 ManageSieve PLAIN 均被拒。相同的协议会话测试在 fastcore 对 PostgreSQL（61.40 秒）及 fastcore 对 spg（49.94 秒）两个组合通过。管理员目录写入与审计故障用例也在 Redis 7.4 和 Valkey 9.0 各通过一次。

### 2026-12-03 自托管冷安装演练

从冻结提交 `554d07404d3568e386424848749b4a03617e82b9` 构建 Linux amd64 应用镜像、SQL core 镜像与自托管归档。归档校验和通过。分别部署到全新的 Kevy 和 PostgreSQL 环境，完成通行密钥登记、服务停止时的主机恢复、具名管理员创建与退任。两次演练都在后续的邮箱认证器检查发现同一问题：停止共享 Kevy 后，Web 登录将存储故障报告为 HTTP 429，演练失败。修正提交 `5e1333ea` 区分共享策略不可用和已触发的来源封禁，故障时拒绝新登录。须在修正版镜像上重新完成全流程，正式发布继续等待。

修正后的远端专项验证已通过。启用 `mailrs-auth-guard/kevy` 后，共享存储断开时，来源检查、密码门控和协议密码校验均报告服务不可用。HTTP 集成用例 `a_guard_outage_returns_service_unavailable_without_a_cookie` 验证正确密码在故障期间得到 503，响应未签发会话 Cookie。默认功能的 54 项登录防护测试及 4 项协议门控测试通过。上述记录仅覆盖代码级验证，两种发行镜像的全新安装另行验收。

### 实例审计读取与导出

HTTP 管理清单的 106 项中，域管理 4 项和审计 2 项已迁入独立管理会话。远端 HTTP 测试通过了具名实例管理员访问、域管理员和邮箱凭据拒绝、旧管理会话浏览、导出前重新认证、成功导出记录稳定管理员 ID。同期 7 个集成测试程序共 9 项通过。MCP 审计工具仍属于待迁移的服务凭据入口。当前开发版将日常浏览限制在最近 200 条事实内；完整保留期的记录走单独的导出入口。发行包演练还需验证恢复后的管理身份能读到升级前的审计事实。

### 收件别名与 SMTP 提交

在冻结镜像 `3.0.0-dev.554d0740` 的 Kevy 和 PostgreSQL 两套独立 Compose 安装上，以新建邮箱和指向它的显式别名做了实测。SMTP 对端发到别名的信在目标 INBOX 按 Message-ID 只找到一份，To 保留原始别名。向同一台 SMTPS 提交服务器使用同一有效邮箱密码，别名 AUTH PLAIN 返回 535，主地址认证成功。此处验证的是收信与提交登录；From 代发授权另行验证。

在 `3.0.0-dev.0e4d1236` 的 Kevy 安装上，实际 SMTP 对端投递到收件别名后，目标邮箱收到了保留原 To 的邮件。分别连接 SMTPS、IMAPS 和 POP3S，使用同一正确密码，别名登录均遭拒，目标主邮箱三种登录均成功。该次运行未包含 Web 别名登录；新增的安装包用例将同时核对 Web 返回 401、没有签发 Cookie，并确认主邮箱仍可登录。

冻结的 `3.0.0-dev.62879eca` amd64 应用镜像（本地镜像 ID `sha256:ebb8136d610c385afb677364cf2026c2f48051d2ce61d748302a5465af98f1e6`）在 Kevy 上完成冷安装与新卷恢复，验收程序退出码为 0。用正确密码登录 Web、SMTPS、IMAPS、POP3S 时，收件别名均被拒绝，主地址均成功，SMTP 投给别名的邮件保留原始收件人。撤销第一台设备的应用密码后，其已连接的 IMAP、POP3、ManageSieve 和 SMTP 会话全部关闭；第二台设备的 IMAP 会话仍可执行命令。恢复后已核对原邮件及二进制附件、邮箱 Web 会话、管理授权审计、新的双向邮件及 DKIM 签名。上述结果使用更新的协议与别名验收脚本，属于该冻结候选的 Kevy 安装。

冻结候选 `3.0.0-dev.2d6cb5f3` 的两种后端已完成空卷冷安装与恢复，合并运行退出码 0。从开始恢复到核验邮箱，Kevy 为 73.07 秒，PostgreSQL 为 95.82 秒；到验证新收件及 DKIM 签名回复分别为 87.59 秒和 115.84 秒。恢复后的邮箱保留原邮件、二进制附件与邮箱 Web 会话。这些时长采用隔离环境的数据量与设备。

同一候选与旧开发安装包 `2.265.0-dev.9f950d17` 已分别在 Kevy 和 PostgreSQL 完成升级及回滚，两轮均通过。升级后可读原邮箱样本；回滚后，备份之后撤销的会话仍被拒绝，新增投递重复对账两次仍只留一封，外部 SMTP 对端收到回滚后的新信。PostgreSQL 实测旧版打开 schema 75，升级为 77，隔离回滚卷又由旧版打开 schema 75。这组结果覆盖所列开发镜像；公开稳定 2.x 套件和托管 ARM64 镜像需按发布工作流分别验证。

同一提交的 PostgreSQL 核心镜像（amd64，本地镜像 ID `sha256:19333917daaac1c638d55465b3d34ab55c79f6688690e69b3034c3f37b0e3537`）也在空卷上完成了上述设备撤销和主地址登录检查，程序退出码为 0。新卷恢复后，旧服务凭据被拒，重新取得所有者同意的服务可以代发；SMTP 对端验证了别名邮件的签名，撤回发件授权后立即禁止代发。恢复到核实原邮箱用时 75.17 秒，到确认新邮件收发和 DKIM 签名用时 91.79 秒；同批次 Kevy 的对应时间为 66.59 和 77.11 秒。

### 主机恢复、会话吊销与审计的一致性

提交 `5394e79b` 修正了先替换验证因素、随后写审计可能造成的部分成功。故障测试从早期开发版实际使用的因子流格式读入已登记因素，再令审计列表不可写。主机恢复和撤销会话均失败，原因素与会话代次保持不变；恢复审计存储后重试，两次变更各有一条事实并绑定原管理员 ID。Kevy 上的安装测试 4/4 通过，Redis、Valkey 另各跑了一次此故障用例。切换前须停止旧版管理写入者。

### 本机引导身份和恢复边界的复核

两种 core 的实际引导可执行文件已在同一个隔离安装上验证。空实例的安装身份是 null，初始化后两者返回相同的安装 ID 和创始人 ID，错误用户名不能接管安装。共享存储停机后两个命令均以失败退出，标准输出为空。自托管配置套件通过 29 项。

冻结提交 `5e1333ea` 的镜像构建缺少编译中的 Rust 依赖文件，未进入冷装。两个 Dockerfile 的应用构建和 SQL 构建曾共用可写 target 缓存；候选修改将依赖保存在镜像层，每次源码构建独立写入。需以冻结的新提交验证两份镜像及两种后端的恢复，再登记为通过。

恢复验收加入四条边界：备份中的管理 cookie、在途登录挑战、未核销的登记码和未结束的登记挑战都必须失效。已登记且仍授权的通行密钥须可重新登录，主机重新发码后须可完成登记。套件使用校验过的 core 镜像在隔离的恢复存储上写入新的安装会话代次，写入失败时恢复命令应返回失败。远端定向回归和发行包冷恢复分别记录结果。

开发提交 `9b207b8f` 的公开契约已登记七项管理会话操作，另有 99 项仍声明旧凭据。逐方法清单末列从 OpenAPI 读取有效安全方案，包括继承的全局声明。这是接口契约计数，实际授权另由 HTTP 权限矩阵和已登记的通行密钥验证。

本次布局回归从已登录的管理菜单遍历 21 个服务器内页及 15 个设置内页。Chromium 和 WebKit 在 390px、2160px 下逐页核对标题、内容边界及横向溢出，另在 390px、1024px、1530px 下切换有数据的目录表，10/10 通过。页面接口使用固定响应，真实数据与登录流程由安装演练验证。恢复镜像工具在 OpenSSL 3 环境通过 21 项测试。

协议身份策略复核发现，已存在但无法解析的账号密码策略会退回安装默认值。修正后只有缺记录才继承默认值，非法策略使该账号的普通密码校验返回存储错误，由协议入口暂时拒绝；修复记录后恢复登录。远端启用 Kevy 特性的应用密码单测通过 5/5，覆盖空值、未知值和非法 UTF-8。

### 管理接口前缀之外的入口复核

106 项清单统计 `/api/admin/` 下的显式 HTTP 操作。已在其他前缀核实两个管理入口，须和相应页面一起迁移，并纳入升级前后的验收。

| 入口 | 当前调用者与校验 | v3 验收 |
|---|---|---|
| POST /api/queue/{id}/retry | 外发队列页按任务 ID 发起，处理函数在邮箱会话上调用 require_admin | 仅持有适当发信运维授权的管理身份可重试。并发点击只释放一个任务；释放、理由、操作员 ID 可追溯。普通邮箱与无关域管理员被拒。|
| GET /api/events/smtp（WebSocket） | SMTP 实时监控页，握手时核对邮箱主体、Origin 及超级管理员权限 | 在管理会话下按可见范围订阅，过期、退出或收回权限时结束既有连接；验证握手和持续接收两阶段。用户收件流 /api/events 继续使用邮箱身份。|

协议登录的读取与账号策略修改已加入独立管理身份的路由组。OpenAPI 中共有 9/106 项声明管理会话。前端生产构建通过，HTTP 和协议登录页面单测 15/15；Chromium 与 WebKit 合计 4/4，验证管理 CSRF、域管理员被拒以及管理凭据过期后保留邮箱登录。浏览器使用固定响应。实际 DAV、JMAP 和网络存储写入的结果单独验收。

提交 `0a7a71ce` 的远端 HTTP 权限矩阵通过 3/3，敏感邮箱视图与管理认证器程序各通过 1/1。安装恢复后原管理 cookie 和未完成的登录挑战均返回 401，已登记的原通行密钥可重新登录。真实 DAV 与 JMAP 程序各通过 1/1：应用密码可登录，切换 app-only 后普通密码被拒；将审计列表置为不可写时，放宽为 allow 的请求失败且政策仍为 app-only。两种后端的自托管归档恢复另行验收。

恢复期间跨代登记的网络存储回归已通过。Kevy 的安装测试 5/5；Redis 7.4、Valkey 9.0 各单独验证了恢复前的登记码、未完成挑战以及“验证已成功、通行密钥即将落库时发生恢复”三种情况。三者均拒绝旧登记，凭主机新发的登记码可成功建立新因素。

提交 `5606c2c0` 将 /protocol 纳入服务器父布局，/api/events/smtp 改用独立管理会话并核对管理 Origin。前端生产构建与 31 项单测通过。Chromium/WebKit 合计 10 项浏览器回归通过，覆盖两种手机尺寸的 SMTP 监控、域管理员被拒、连接关闭后转到管理登录，以及 22 个服务器页面和 15 个设置页面在 390px、2160px 的布局。浏览器使用固定 API 与模拟帧，真实 WebSocket 升级、撤销和空闲关闭另行验收。

队列读取接口已统一筛选运维字段，开发提交 `153f8fb5` 的远端回归通过实际 REST/MCP 请求验证，两条入口都排除合成邮件正文、未知字段，以及混入错误字段的嵌套对象。MCP 保留字符串 ID，REST 保留整数 ID。

队列页使用的四个 HTTP 操作（列表、立即重试、暂停账号列表、恢复或丢弃）已接入实例管理员会话。三个在 /api/admin/ 下，至此公开契约为 12/106；按任务 ID 重试另计。写操作要求同源、管理 CSRF 及近期通行密钥认证，并在变更前记录操作员 ID 和动作。该修改解决入口授权，任务释放与发送进程并发以及中途存储故障仍需单独验收。已启动真实管理身份、权限矩阵与页面回归。

提交 `e6a69f34` 的队列前端生产构建、20 项单测以及 Chromium/WebKit 两项安装会话重试验证通过。提交 `0770b4e7` 的发送进程回归在 runner 通过，确认读取不可解析的任务时原始字节和在途认领均保留。

冻结提交 `a088f6be` 的冷装已构建两个镜像，停用共享存储时登录返回 503 且没有会话 cookie。撤销设备密码后，连续的 IMAP、SMTP 和 JMAP 认证请求触发 429，未能证明 JMAP API 返回凭据已撤销。演练调整为在 SMTP 只发起一次 AUTH PLAIN，并在测试 HTTP 前使用真实主密码和 TOTP 验证机主仍能登录；各协议继续分别核对具体拒绝码。须重新执行套件验证。

主机恢复包已接入两种 core 的引导入口与公开安装套件。密文可以保存到机主设备的文件或 DevOps SecretStore；保管人在独立设备实际解密后，主机通过安装 ID、创始人 ID、前一安装代次原子激活新包并轮换会话代次。核销将一次性证明、限时登记授权和审计记录在同一分片提交。管理界面只返回恢复包代次和剩余数。已加入双连接并发核销、日志不可写、旧代次、跨安装和备份恢复测试，以及两位临时 age 保管人交接并通过浏览器重新登记的套件演练。真实托管密文的读回和机主设备解密尚未验收。

实际 SMTP 监控 WebSocket 在远端通过两项集成测试，覆盖管理身份与 Origin、拒绝查询串凭据、撤销后停止发送以及空闲连接关闭。当前 may_send_as 已移除 super 隐式代发，Web 发信与 SMTP submission 使用该判定。

别名的 REST 列表、创建与删除接入独立管理会话，公开管理契约达到 15/106。按源域筛选列表和删除，域管理员设置目标时也须拥有目标域。真实存储与 HTTP 回归五个程序共 7 项通过。审查另发现旧版共享存储的别名镜像每次启动都会重放，旧记录可能重建已删路由或覆盖现有目标；发布前须验证旧数据升级和重启。

提交 `5c611985` 的别名与管理目录页面已在 Chromium、WebKit 完成 4 项会话与导航验证，前端目录与 HTTP 单测 24 项通过。队列的管理读取、重试与发送进程测试共 5 项通过，包含两条连接同时请求重试只有一次生效。独立恢复包的全栈冷装与还原仍在验收。

V3 Web 启动时已移除旧别名写回。两种后端的主机工具都提供只读的 review-legacy-aliases；从同一隔离快照读取完整路由列表和旧 hash，列出目标不同或已经移除的旧记录，供管理员按投递意图决定。远端真实 Kevy 回归覆盖目标变更、删除、停用、损坏与连续两次核对。托管升级须对实际快照执行该检查。

服务器概览、全站邮件流量和推送统计现在要求实例管理员会话。清单内有 17/106 个 REST 操作声明独立管理会话。清单外的 GET /api/queue 同样涉及所有账号，已限制为实例管理员，并在存储读取失败时返回错误。推送汇总与按日明细共用管理表格，日期使用行标题。前端生产构建及 18 项单测通过，Chromium 和 WebKit 共 4 项导航与布局验证通过，包含 390px 下展开推送明细、日期保持单行和页面宽度。恢复包的真实 Kevy 测试已验证并发核销只有一次成功、轮换使旧包失效、备份还原后不能复用旧包。

域名启用和移除托管已在调用 core 之前持久记录操作意图，成功后记录结果。真实管理会话测试在审计计数器无法写入时分别尝试启用和移除，均返回 503，并直接查询 core 确认托管状态保持原值。恢复审计存储后两项操作均成功。远端队列计数故障测试也已通过，覆盖非零计数、邮箱身份拒绝以及存储类型错误返回 500。

运维监控的状态、历史、设置静音、结束静音和维护模式五个 REST 操作已迁入实例管理员路由；当前清单为 22/106。真实 ops daemon 验证了持久记录的操作员 ID 与安装管理员一致，拒绝伪造操作人、缺少 CSRF、域委派和邮箱登录。审计计数器故障时静音返回 503，直接读 daemon 状态确认没有新增静音；通行密钥认证超过窗口时维护请求返回重新认证。MCP 的服务身份仍待迁移。监控前端已修正缓存刷新目标，构建和 27 项页面、请求契约与 HTTP 单测通过。

运维监控在 Chromium、WebKit 通过 4 项回归，覆盖维护模式提交后的立即刷新和委派导航。DMARC 的两个聚合查询已移到实例管理会话，清单为 24/106。现有入库存储键由报告方和报告 ID 组成，未包含域；元数据、明细和索引分开写入。旧记录缺乏逐行归属证据，域委派暂时不能查看这些报告。后续若开放按域读取，须验证同一报告方在不同域复用 ID、并发写入和旧数据隔离。iOS、Android 的 DMARC 读取仍使用邮箱客户端，管理入口迁移列入客户端验收。

管理页从会话接口读取主体 ID、会话证明与完整域集合。标签页再次可见时重验，在主体、会话或域范围变化时重新建立查询缓存并清除编辑状态。写入前若发现操作界面绑定的会话已变化，前端终止原操作。DMARC 页面、HTTP 和运维契约的 20 项前端单测通过。跨标签页与域缩权的 Chromium、WebKit 验收另计。

新签发的邮箱 agent key 在所有者记录和索引中保存相同的独立凭据 UUID。每次认证核对两份记录并检查可选的 RFC 3339 到期时间；保留旧版两端均无 UUID 的记录，须在迁移中核对和轮换。升级预检按完整绑定统计悬空索引。实际存储与 HTTP 已验证新旧记录错配、过期、撤销、发送范围、密钥审计和过去时间拒绝；前后端创建请求共享的契约样本已使用有效的 scope 与到期时间。邮箱 key 的凭据 ID 尚不能代替独立服务主体 ID。旧版本不执行新的到期判定；回滚须隔离 v3 写入并恢复匹配的旧快照，禁止直接用旧版接管含新凭据的存储。

管理会话跨标签页撤销、更换主体与缩减域范围的浏览器验证在 Chromium、WebKit 共通过 12 项。邮箱 key 到期设置与请求契约的前端单测通过 68 项，生产包构建通过。

邮箱会话续期改成存储层原子 GETEX，避免并发注销后由旧请求重新写回凭据。已建立的邮箱事件、JMAP 与 MCP 流使用只读凭据复核，覆盖闲置期间和输出前；JMAP WebSocket 的请求帧另核对与 HTTP POST 一致的权限。已完成的真实服务回归覆盖删除账号、撤销会话、发送专用 key、同源 WebSocket 以及 JMAP 权限。自然到期与密码策略切换的长连接回归单独验收。

### 邮件协议逐动作核对

下表按实际命令分组。同一连接上的命令共享认证入口；验收仍须在命令真正读出数据或提交写入的位置核对目标资源。

| 入口与动作 | 资源边界和验收条件 | 核对过的实现位置 |
|---|---|---|
| SMTP 入站 RCPT 与投递 | 使用收件路由解析主地址、别名或组。验收同时检查别名邮件到达目标和别名作为登录名被拒。 | receiver/src/smtp_session/events/rcpt_gate.rs、两个 core 的收件目录 |
| SMTP submission AUTH、信封发件人、DATA 中的 From | 以认证邮箱核对信封与信头代发权。分别撤销代发和登录凭据，检查下一封提交及已打开连接。 | receiver/src/smtp_session/{auth,signed_in}.rs、events/data/sender_gate.rs |
| IMAP LIST、LSUB、STATUS、SELECT、EXAMINE、SEARCH、FETCH、IDLE | 区分目录、元数据、正文和持续订阅。分别检查普通读取、跨邮箱路径、空闲时撤销以及 FETCH 设置已读标志的情况。 | mail-protocols/src/imap/{commands,fetch,idle,session}.rs |
| IMAP STORE、COPY、MOVE、APPEND、EXPUNGE、CLOSE、文件夹增删改、订阅和退订，以及相应 UID 命令 | 读取与修改分别检查。COPY、MOVE 同时检查源和目标；CLOSE 及带副作用的读取也纳入只读验收。 | mail-protocols/src/imap/{commands,store,moves,append,folders}.rs |
| POP3 USER/PASS、STAT/LIST/UIDL、TOP/RETR、DELE/RSET/QUIT | 按登录邮箱选择 maildrop。分别核对元数据与正文、标记删除、回滚、QUIT 提交；撤销发生在标记与提交之间也需覆盖。 | mail-protocols/src/pop3/{mod,maildrop}.rs |
| ManageSieve AUTHENTICATE、CHECKSCRIPT/HAVESPACE、LISTSCRIPTS/GETSCRIPT、PUTSCRIPT/SETACTIVE/DELETESCRIPT | 区分语法或容量检查、读取当前用户脚本和修改投递规则。验收跨用户隔离与修改前撤权。 | mail-protocols/src/managesieve/{mod,auth,script}.rs |
| CalDAV/CardDAV 发现、PROPFIND/REPORT/GET、PUT/DELETE | 发现重定向、集合元数据、对象内容和对象修改分别验收，覆盖无凭据和其他用户的集合。 | webapi/src/handlers/{dav,dav_auth}.rs、crates/dav |
| JMAP POST、WebSocket Request、推送和 EventSource | HTTP 与 WS 对同一方法执行相同授权，推送连接不能延长凭据寿命。分别覆盖邮件与提交权限、账号 ID 和推送撤销。 | webapi/src/handlers/jmap/{auth,ws,push,submission}.rs、webapi/src/session/grant.rs |

IMAP、POP3 和 ManageSieve 的 Guarded 目录以及 SMTP signed_in 在重新订阅登出事件时扫描连接；当前扫描按“账号密码已清除”判定。它不能证明丢失通知期间单把应用密码吊销、密码策略切换、账号删除等情况均已生效。正式版须分别覆盖上述条件和目录暂时不可用，并验证只影响有关主体。上述源码核对与各协议的运行验收分开登记。

Fastcore 创建账号时在同一事务写入账号和初始权限；修改已有账号时原子更新指定字段；恢复时在同一事务检查地址空闲并写回账号和权限。远端回归已验证旧恢复记录不能覆盖同地址新账号的字段和权限，删除后的资料修改也不能重建账号。邮件协议的凭据分类与会话审计描述各有一项单测通过。

端口 25 的 DANE TLSA 区域记录读取已迁入实例管理员路由。路由清单更新为 25/106。无 receiver 上报时应答 503；域委派访问应答 403，缺管理会话应答 401。完整管理登录流程的回归另行登记。

稳定身份迁移还有一个必须覆盖的入口。core-sync 的 sync_account 目前按地址复制账号；目标创建返回 Conflict 时，会把源端的密码摘要写到该地址。目标端的地址冲突也可能来自收信别名或等待清理的账号。3.0 的迁移接口须携带源端的账号主体 ID 和邮箱资源 ID；重复同步时仅在两端 ID 都匹配后允许更新，以原子条件写入防止检查后被替换。旧库首次分配 ID 时保留持久映射，再次迁移和恢复须读回原映射。验收覆盖正常重跑、目标同名新账号、别名、等待清理、旧快照和真正的删除重建。普通账号创建接口不接受调用者指定内部 ID。

开发分支的管理契约现覆盖 28/106 个 REST 操作。实例级投递监控补入发送 IP 黑名单检查、信誉快照以及含每邮箱计数的垃圾邮件反馈。历史报告为空和报告读取失败应有不同响应。端口 25 的 TLSA 检查已在真实注册与登录的管理员会话中通过，覆盖缺会话、域委派和实例管理员三种情况。

新建账号在 Fastcore 与 SQL core 都开始分别保存随机的用户主体 UUID 和邮箱资源 UUID，内部目录响应以可选 identity 返回这对标识。SQL 迁移序号为 77，保留 2.x 账号，尚未映射的记录返回空身份。此阶段不使用空身份作授权依据。两个后端的新增、修改、旧库升级和再次运行迁移须在远端验证。旧库回填、迁移保留 ID、凭据绑定到用户 ID 以及按资源 ID 授权仍列为发行前工作。

真实 Kevy 和 HTTP 流的回归已验证：管理密码策略改为仅限设备密码后，已有的 Basic JMAP 流结束；独立设置到期时刻后，空闲的邮箱流未延长会话寿命；MCP 流随密钥自然到期关闭，后续 REST 与 MCP 请求均返回 401。另一项长连接用例检查撤销、改密、删除账号以及保留无关用户连接。账号独立字段的两线程并发测试和同地址恢复保护两项通过。管理端全路由邮箱凭据矩阵、敏感邮件视图、软件通行密钥登记和实例监控的远端回归共五项通过，覆盖域委派拒绝、非零反馈以及存储损坏时返回错误。

邮箱浏览器登录产生的会话现携带签发时的身份对。REST、MCP、邮箱事件和 JMAP 订阅复核当前目录记录。旧会话仅在旧账号也还没有映射时继续工作；为旧账号回填 ID 后需重新登录。SQL core 的凭据查询、协议登录和清密判断直接读取当前数据库行。发布顺序须先升级并验证 core，再启用需要身份响应的 webapi；旧 core 的布尔状态响应不足以确认身份。

邮箱 agent key 的 API 签发沿用刚通过认证的邮箱身份对；主机签发命令从 core 读取当前身份。索引与持有人记录均保存这对 ID，REST、MCP 与订阅检查索引、记录和当前目录三者。独立的凭据 UUID 继续标识每把 key。旧邮箱完成身份回填后需要重新签发旧 key。此处仍是邮箱委托凭据，服务主体及其动作、资源和归属须单独实现和验收。

旧库并发回填的远端回归在 PostgreSQL 和 SPG 均通过。每次与 Fastcore 对照，两个并发请求返回同一身份对，再次回填分配数为零，密码摘要和创建时间保持一致。邮箱身份复用、会话摘要存储、删除清理、设备密码策略和流到期的四个网络用例均通过。仅发信 key 的实际 HTTP 权限回归及缺失、重复绑定统计也已通过。

开发版在独立的 core 导入操作中传递身份对；目标仅在主体 ID、邮箱 ID 和启用状态均匹配时更新已有账号的密码。停用账号在创建于目标库时保持停用。迁移先检查两侧完整目录，Fastcore 对照原始账号与索引，SQL 从库表读取。损坏资料、同名异主体、别名、等待清理的地址以及跨后端的往返复制须通过当前提交的实测后才能切换生产。

远端对 Fastcore 和 PostgreSQL 执行全套 core RPC 对照通过，同一套对照在 SPG 也通过。损坏或缺索引的 Fastcore 账号阻断迁移的用例通过，停用账号重复迁移两次后仍停用的用例通过。迁移预检还需检查两侧别名，目标已有同名不同投递地址、旧库停用规则或多目标规则都要先调和；检查应发生在写第一个密码前。

设备密码的签发记录已加入原用户 ID 和邮箱 ID。SMTP submission、IMAP、POP3、ManageSieve、DAV 和 JMAP 的设备登录须与当前目录同时匹配这两项；旧版记录只可用于同样未映射的账号。JMAP 的已有 Basic 连接也须重验当前邮箱和原凭据。协议登录、已有连接和恢复混合快照的实测列为此项退出条件。

2026-12-04 在 Linux 用提交 `62879eca` 的 fastcore、SMTP receiver 和共享凭据存储通过已登录连接的撤销验收。用同一邮箱的第一把设备密码同时登录 IMAP、POP3、ManageSieve 和 SMTP，再用第二把设备密码打开 IMAP；撤销第一把密码后四条旧连接均收到签出，第二把密码原有的连接继续接受 NOOP。另有四项协议认证防护用例通过。PostgreSQL 和最终安装包的验证单独记录。

筛查和外发抑制名单都包含整个实例的数据。管理 REST 清单中已有 33/106 个操作绑定安装管理员会话。浏览器从 OpenAPI 的方法与路径选择管理会话，修改请求再绑定当前显示会话的 CSRF 证明。筛查的真实 HTTP 回归已覆盖普通邮箱、旧超级邮箱、域委派、实例管理员、撤回记录与操作者 ID。Chromium 和 WebKit 均已验证从筛查表单提交到刷新记录，相关前端单测 24 项通过。

跨库迁移预检的 12 项 core-sync 测试通过，包括目标别名冲突时保留原密码及同名不同身份账号的邮件。设备密码归属在 PostgreSQL 和 SPG 的收件目录与 SMTP 提交目录均通过对照。新 HTTP 身份与长连接回归通过，IMAP 已实测旧设备身份被拒并进入失败审计。已有 SMTP、IMAP、POP3 和 ManageSieve 连接的单凭据撤销仍须分别实测。

外发抑制名单区分未提供 address（明确清空）和提供空地址（400），修改前先记操作意图。iOS 和 Android 的旧模拟服务返回字符串列表，生产接口实际返回含 email、source、reason、added_at 的对象列表。客户端保留对旧记录的读取，模拟服务改用真实结构。两端使用独立管理会话的全流程仍属原生客户端验收范围。

已在两个独立安装项目验证冷恢复。Fastcore 和 PostgreSQL 演练均使用冻结镜像提交 123d6a2284b05f891081b81d，PostgreSQL 在新卷恢复邮箱、共享状态与数据库，重启后恢复了安装管理员的授权审计、原邮件及附件、原 Web 会话，并能接收新邮件和发出 DKIM 验证通过的回复。此结果属于该冻结包；33 项管理会话契约及新的目录身份导入属于后续提交，最终候选还要用自己的发布镜像再演练。

抑制名单的真实 HTTP 回归已通过：邮箱凭据、域委派和缺少 CSRF 的删除均被拒；空过滤条件后记录仍在，指定地址删除、全表清空和不存在地址的 404 均有正反例。管理台新增抑制名单页，与队列共用父级布局，单条恢复与全部恢复均需确认。

管理员可以在管理台登记具名备用通行密钥，最多八把。登录验签与既有会话均绑定实际使用的那把密钥；删除后，其他密钥建立的会话继续可用，最后一把须经主机恢复替换。首次登记的旧记录仍能登录和追加新密钥。新增与移除在同一存储提交中记录审计，新增过程绑定发起会话和短时一次性挑战。Chromium、WebKit 已通过域委派管理自己的备用密钥、最后一把删除控件禁用，以及 24 个服务器页和 15 个设置页的两种宽度布局检查。

管理台的通行密钥页也支持为当前管理员登记验证器。启用前须重新验证管理身份，并用验证器确认新密钥；启用成功后一次性显示八个备用码，已有管理会话全部失效。此后登录先验证通行密钥，再核销当前验证码或一个备用码。停用验证器也需要近期管理认证和第二因素。登录和停用共用按管理员计数的五分钟窗口，只有持有有效通行密钥或近期管理会话的请求可以消耗尝试次数。安装审计保留因素启停、管理员 ID 和登录方式。遗失通行密钥仍走主机恢复。真实认证器协议回归和双浏览器设置流程已加入发布验收，结果待核实。

冷备份可能含备份后已移除的管理员通行密钥。当前恢复钩子原子更新会话和已登记因素各自的代次，恢复包常规轮换仅更新会话代次。恢复后由主机针对各管理员签发新的登记凭据，重新登记后仍保留原管理员 ID。真实 HTTP、安装存储与恢复包共 12 项回归通过，覆盖二次密钥登录、特定设备会话失效、旧快照拒绝、重建登记及恢复包轮换。新安装镜像带有恢复后重新登记的能力标记，镜像级验收单独执行。邮箱、服务身份、其他长期授权仍须分别验证快照后的撤销策略。

安装管理员会话已覆盖 106 项管理 HTTP 操作中的 36 项。OAuth 客户端列表、删除和已关闭的注册入口均已通过真实 HTTP 权限回归；注册返回 403，列表隐藏客户端密钥。当前 Web 单元套件 246 个文件、1,703 项通过。

欺诈规则的逐封命中记录包含信封收件人和 Message-ID。该读取操作已改为要求实例级管理会话及十分钟内的通行密钥认证，审计仅写规则、天数、条数及操作者 ID。远端已验证实例管理员可读、域委派与邮箱凭据被拒，认证超时要求重新验证。至此累计 37/106 项管理 HTTP 操作已迁移。

撤回批次的列表、确认、放弃和整批放回已迁入安装管理台，累计 41/106 项。每个决定执行前写入审计，core 与 Web 的结果使用同一管理员 ID。重复决定返回 409，无对应批次返回 404；损坏的批次或候选记录返回 500，候选修复后可再次决定。Chromium 和 WebKit 已验证管理会话放回批次及全页布局，39 项关联 Web 单元测试通过。并发裁决和处置中途进程退出需在双后端另验。

### 撤回决定的并发与恢复

提交 `afd1bfeff` 在 Fastcore、PostgreSQL、SPG 上验证了同一批次并发确认和放弃时只有一种选择生效。操作者的稳定 ID 随首次选择持久保存。测试在决定写入后释放锁，验证后续请求可继续原决定，且无法改选；这覆盖了该中断边界。逐封处理期间实际终止进程、核对已移动邮件及通知仍待演练。

### 服务目录和管理页

安装管理员可登记和停用服务身份。并发提交同一个 ID 的实际 HTTP 回归返回 201 和 200，审计只有一次创建。重复停用保留一次审计，已停用的 ID 再次登记返回 409。首轮实测发现服务目录没有与审计列表共用分片，导致登记返回 503；修正键名后权限、管理员登记、对象隔离三个测试程序共五项通过。邮箱授权、令牌签发与撤销另行验收。新增页面沿用服务器管理父布局；Chromium 和 WebKit 均已模拟登记响应丢失后重试及停用，并在两个宽度逐页核对管理与设置区内容边界。

### 邮箱所有者向服务授权

只有完成近期密码确认、绑定稳定主体及邮箱 ID 的个人会话可以同意服务访问，并签发或轮换凭据。管理台登记的服务 ID 供邮箱所有者填写，允许的动作和绝对到期时间由所有者指定。列表、会话正文和从中心邮箱发送分别裁决。每次调用重新检查主体、邮箱、授权、凭据、服务状态和恢复代次。服务发信使用调用者提供的内容，审计记录发件地址、Message-ID 和发起凭据。域别名代发、协议长连接和由中心证明的员工身份仍需单独验收。

远端 HTTP 已验证个人确认、别的邮箱与旧 agent key 被拒、授权幂等、真实会话读写、凭据轮换、撤销、服务停用、自然到期、恢复后失效和单邮箱失窃重置。Chromium 和 WebKit 均验证设置页授权、显示一次密钥、轮换和撤销，并以两个视口重新逐页核对 25 个服务器页和 15 个设置页。账号同名重建的专项回归还核对了旧 API key 的名称不可见、旧凭据不能被新所有者撤销。

冻结提交 `66af8e62` 的 PostgreSQL 发行镜像在编译时发现一项只由协议测试调用的 SQL 辅助方法，警告按发行构建策略升级为错误。该次双后端恢复演练未开始。提交 `c0fda9eaf` 已将方法限于测试构建，后续镜像须重新验证。

补充验证：两个并发轮换请求使用相同旧凭据 ID，只有一个取得新凭据，另一个返回 409。仅有列表权限的调用者收到空正文预览。失窃重置使这一邮箱的已有服务授权失效，同时另一邮箱对相同服务的授权仍可用。远端 Web 全套通过 246 个文件、1704 项测试。双后端冷恢复脚本现要求验证旧服务密钥失效、原授权历史保留和重新同意后签发成功；实际镜像结果另记。

### Webhook 订阅的管理权限与签名密钥

实例管理员通过独立管理会话列出、创建和删除订阅，累计迁移 44/106 个管理 HTTP 操作。创建或删除前必须成功写入管理员审计。管理列表仅显示回调来源，个人设置显示自己的完整回调 URL 和已保存的过滤条件。签名密钥仅随创建响应返回一次。邮箱 MCP 工具按当前邮箱限制操作，并从创建审计中移除了完整回调 URL。

PostgreSQL 和 fastcore 的实际 HTTP 契约测试均验证了列表的序列化内容，以及遇到损坏订阅时返回错误。权限测试验证了个人会话、域管理员、实例管理员和旧 agent key 的访问边界。前端构建及 39 项关联单元测试通过。

### 账号过滤规则与配额显示

Sieve 规则的读取、保存和删除已迁入实例管理员会话，累计 47/106 项。写入先记录管理员和目标邮箱；保存使用与邮件协议相同的脚本解析、转发目标校验和所有者通知。远端 HTTP 回归验证了同一规则可转发到本实例的另一域，非法语法与未验证的外部地址返回 422 并保留原规则。邮箱会话和域管理员均无法读取他人的脚本。账号目录的其他管理操作仍需迁移。

管理页在读取规则失败时显示重试操作，成功读取后才开放编辑。配额列直接使用账号列表响应里的字节数；一页 20 个账号省去 20 次额外读取。远端前端构建和 85 项关联单元测试通过。

### 域管理员的邮箱配额

配额读写已接入具名管理员会话，覆盖 49/106 个管理 HTTP 操作。域管理员可以读写委派域内的邮箱，越域请求返回 403。后台先验证邮箱存在再改投递配额。fastcore 与 PostgreSQL 的 HTTP 契约验证了配额读取只返回字节数，给不存在的邮箱写配额返回 404，两处共享存储均未生成孤立的额度记录。远端管理回归覆盖旧邮箱管理员凭据、跨域、CSRF、地址大小写及非法负数。配额为零或 -1 时，账号页与收信服务均按无限额处理。

### 账号目录读取

账号目录 GET 已切到具名管理员会话，累计 50/106 项。域委派返回的每一行都核对主地址域名和目录域名；行内省略恢复地址及清除密码的操作者。远端 HTTP 回归验证了实例管理员可见全部、委派管理员只见自己的域、邮箱管理员无法读取。自托管脚本已按 2.x 和 3.x 的实际会话分别验证目录；包含这次改动的发行镜像仍待演练。账号创建、编辑、删除及旧邮箱 MCP 的管理权限仍须迁移，账号页独立管理登录的完整操作流程也仍须验收。

### 账号创建

创建账号要求独立管理会话、近期通行密钥认证及管理 CSRF，累计 51/106 项；目标域必须已由本实例托管并处于管理员的授权范围内。创建意图与 core 的成功审计均绑定管理员 ID。远端实际 HTTP 回归覆盖越域拒绝、未托管域、弱密码、重复地址、大小写归一、忽略调用者提供的密码摘要及管理权限字段。Chromium 和 WebKit 均已验证两种手机宽度的创建表单以及桌面和窄屏的全页布局。最终候选还须验证安装管理员从独立登录到管理账号的完整浏览器流程和原生客户端兼容性。

### 邮箱资料编辑

累计 52/106 个管理 HTTP 操作通过独立管理员会话验证。域管理员可修改授权域内邮箱的显示名，实例管理员可同时修改显示名和恢复邮箱。Kevy 与 PostgreSQL 分别用一次原子写入更新所提供的字段。审计记录管理员 ID、目标邮箱及字段名。远端 HTTP 回归覆盖越域、缺少 CSRF 和域管理员混合提交受保护字段时整笔拒绝；双后端契约回归验证两项同时更新、单项更新保留另一项和目标不存在时的返回值。

### 密码重置与失窃处置

累计 54/106 个管理 HTTP 操作要求独立管理会话。查看某个邮箱的 agent key 清单和重置密码均要求实例管理员近期使用通行密钥登录，重置还校验来源和 CSRF。测试覆盖普通邮箱、仍持旧管理权限的邮箱、域管理员和过期确认。真实存储回归核对了常规重置后的会话撤销、失窃时的密钥清单变更、应用密码及服务授权撤销、同一服务的其他邮箱授权继续有效，以及意图与成功审计的管理员 ID。MCP 的旧权限入口另需迁移；最终候选还要验证密码写入与凭据撤销之间发生进程或存储故障时的恢复。

### 邮箱删除与恢复

累计 56/106 个管理 HTTP 操作要求独立会话。删除及保留期内恢复均限近期以通行密钥认证的实例管理员，审计意图和结果使用管理员 ID。恢复流程在账号重新可登录前撤销旧会话、agent key、应用密码、密码重置令牌和重置码、OIDC 授权及该邮箱的服务授权。远端 HTTP 验证旧凭据在恢复后继续被拒绝，其他邮箱的登录未受影响，对已恢复邮箱重复操作返回 409 且保留其新会话。Kevy 与 PostgreSQL 的契约用例分别验证了旧重置码和 OIDC 刷新令牌的清理、另一邮箱的令牌保留、邮件及原主体 ID 恢复。最终候选仍需在真实升级副本验证中途断电、并发恢复与已建立的原生协议连接。

### 独立账号管理页

账号页可以直接使用管理通行密钥进入。域管理员可建邮箱及改显示名；密码、密钥、权限组、Sieve 和删除操作仅在实例管理员界面显示。两个角色的操作继续由服务端分别授权，权限组列表查验主邮箱，查询失败在页面呈现错误。账号表单的草稿绑定管理会话，移动端与桌面端切换时保留。累计 57/106 个管理 HTTP 操作完成迁移。自托管浏览器演练新增从空邮箱目录进入账号页、真实创建并删除临时邮箱的步骤；其发布镜像实测须按冻结提交记录。

### 发件人黑白名单

管理 HTTP 操作累计迁移 60/106。发件人名单作用于全实例，读写需要实例管理身份。新增和删除在修改名单前以管理员 ID 写入审计意图，旧版“非垃圾邮件”生成的字符串 ID 仍可删除。远端 HTTP 回归核对了域管理员拒绝访问、缺少管理 CSRF 的写入被拒、名单修改、重复删除返回 404，以及审计主体。前端构建和 93 项关联单元测试通过。邮箱 MCP 工具的权限仍按其单独的迁移清单跟踪。

冻结版 `dfe38ae4` 的 Kevy 和 PostgreSQL 安装包均已在远端完成冷安装与新卷恢复。两轮都核对了原邮件及二进制附件、已登记的恢复地址、旧服务凭据被拒、重新同意授权，以及恢复后新邮件的投递和签名回复。发件人名单提交 `d98cbd64` 对应的 8 个 Chromium/WebKit 浏览器用例通过，含 390px 和 2160px 逐页布局检查。最终 3.0.0 候选的升级和回滚仍需另行实测。

### 系统配置

累计迁移 64/106 个管理 HTTP 操作。实例管理员可通过独立管理登录查看配置、修改运行时生效的项目、清除旧覆盖值。兼容的 POST 和页面使用的 PUT 执行同一套校验，DELETE 恢复默认值。写入前记录带管理员 ID 的意图，成功后记录配置名，HTTP 审计省略提交值。远端 6 项后端测试通过，覆盖角色和路由矩阵、旧 POST 入口、CSRF 拒绝、配置来源、只读配置拒绝以及重置后元数据清除。关联前端构建与 105 项单元测试通过。

### 公开 2.x 升级基线核查

2026-12-03 通过 GitHub Releases API 翻完 `goliajp/mailrs` 的发行记录，按 release.yml 的 2.x 稳定版本号、安装归档、SHA-256 校验文件和镜像清单条件筛选，符合条件的记录为零。现有冻结包冷恢复覆盖新装及还原；它不能作为跨大版本升级记录。正式 RC 前需从可追溯的 2.x 源提交准备稳定安装包，核对应用与 PostgreSQL core 镜像摘要，发布并重新下载校验，再以两个旧实例的数据进行升级及回滚。托管 2.264.0 的固定 ARM64 摘要有独立的升级演练。

### 公开升级的版本溯源

2026-12-03 线上 health 返回 2.264.0、Kevy 正常，未提供源码提交号。匿名读取 GHCR 的 2.264.0 应用镜像得到 release.yml 记录的 ARM64 摘要；其 OCI 配置没有版本与提交标签。公开 PostgreSQL 镜像仓库的匿名读取返回 403。现有证据可用于固定托管镜像演练，尚不能确认线上二进制对应的源码提交或公开 PostgreSQL 升级基线。

公开套件间升级现在比对旧发行标签指向的提交、包内 VERSION 和 COMMIT、包内及单独发布的镜像摘要清单。测试程序分别在升级前、升级后和回滚后读取运行中的 Web 与 core 版本和提交。工作流静态检查通过；远端安装配置和镜像工具共 50 项测试通过。开发镜像升级演练和最终公开制品的结果分开记录。

冻结提交 `b5c54012` 的 Rust 全量回归有两项失败。第一项暴露了真实兼容问题：旧 Kevy 档案可能没有新版目录的必填字段，读主体 ID 时解码整个目录记录会使恢复返回 500。修复后实际 HTTP 回归先确认损坏的主体 ID 被拒且邮箱仍保持删除状态，再还原旧档案并核对邮箱、邮件文件、权限和审计。第二项是长连接测试仍用邮箱管理员执行已迁移的账号删除。现用真实通行密钥和独立管理会话执行同一请求，并验证 JMAP WebSocket 随原认证凭据失效而关闭，另一邮箱的连接仍保持。两项均已在远端通过。系统配置提交的八个 Chromium/WebKit 浏览器用例也已全部通过。

### 邮箱及服务的代发授权

66/106 个管理 HTTP 操作已迁移。实例管理员在服务器账号页编辑邮箱的显式代发地址，域管理员与邮箱会话均不能改动。远端 HTTP 验证了新建收信别名不会增加代发权限，授予和撤回后原邮箱会话可立即读到最新权限；写入要求管理 CSRF 并记录实例管理员 ID。账号管理前端的 106 项关联测试，以及 Chromium/WebKit 的 8 项布局回归通过。

邮箱所有者可在服务授权中逐个选择该邮箱已获准的代发地址。旧服务凭据继续仅以主邮箱发送。实际 HTTP 发送已验证未经同意或管理员已撤回时返回 403，已双重授权的 From 保留显示名，审计按服务、凭据和消息 ID 关联。公开套件演练已增加在 SMTP 对端读取原始邮件、核对回复头与 DKIM 的检查；冻结镜像的实际结果另记。

冻结提交 `8621cbf86` 的远端 Rust 全量闸门以退出码 0 结束。测试日志记录 6723 项通过、11 项忽略。该提交包含旧账号恢复修复，时间上早于服务代发改动。代发功能另在 Chromium 和 WebKit 中完成邮箱所有者选择地址、签发、轮换、撤销凭据的操作以及两种宽度的全页检查，共 6 项通过。管理菜单回归已核对无管理会话的邮箱管理员看不到账号目录、具名域管理员可以看到。

### 本地转发副本

68/106 个管理 HTTP 操作已迁移。实例管理员可从服务器账号页读取和替换本地转发目标。写入需要近期管理认证及 CSRF 校验，保留原邮箱投递，替换时原子更新整组目标。远端通过管理权限、转发投递与存储回归；Web 全量 246 个文件、1,708 项测试通过，Chromium 与 WebKit 的 8 项布局回归通过。

### 冻结安装与真实密文保管演练

提交 `8826c2c8` 的 Kevy、PostgreSQL 安装包均已完成冷安装和新卷恢复。PostgreSQL 重跑核对了原有邮件和二进制附件、新收发及管理员授权审计。在 2.x 候选包升级到该版本的另一项演练中，Kevy 的原邮件、UID、标记和内容摘要核对通过，随后复用登记的管理员通行密钥登录失败。升级和回滚仍须分别通过。

在隔离安装上，通过 studio 调用真实 DevOps SecretStore，两位临时保管人先后加密、存放、读回、解密并激活各自的恢复包。错误私钥无法激活，轮换后旧包被拒，新包一次核销后剩余七个码，重复使用同一码被拒。临时实例和两把 age 私钥已清理，SecretStore 留有两代测试密文。生产机主仍需持有独立私钥并在正式交接时实测。

### Maildir 统计与缓存兼容操作

70/106 个管理 HTTP 操作已迁移。运维监控页提供按需 Maildir 文件统计。服务在独立阻塞线程扫描活动邮箱的 cur 和 new，只统计普通文件。存储目录无法读取时报告服务不可用。计数和旧的会话列表缓存清理入口均要求近期实例管理员认证与 CSRF；两者在执行前记录操作者 ID。此架构的会话列表直接读存储，兼容的清理请求写入审计后返回 204。已核对并修正 OpenAPI 的计数响应及账号管理示例。远端文件计数单测、管理 HTTP 路由权限矩阵和真实通行密钥集成均通过。

PostgreSQL 已实际由候选包 `2.265.0-dev.9f950d17` 升至 `3.0.0-dev.8826c2c8`，再用升级前备份回滚。每次切换都核对了运行中的 Web 和 core 的完整源提交。回滚后旧 SQL core 打开 schema 75，原草稿的 ID、收件人、主题、排版和附件字节恢复，备份时待投的回复也完成投递。两端均为冻结开发镜像；公开稳定包与托管生产仍待各自验收。

提交 `4085f9f9` 的全量运行中，大附件转发测试在创建 Docker 容器时超时。该冻结源的同一测试在 lx64 独立重跑通过，实际验证了转发 20 MiB 原附件并添加 10 MiB 新附件。全量运行保留原始失败结果。

Kevy 使用同一组冻结镜像重新演练，管理员第二次通行密钥登录、别名收信、主地址 SMTP 登录与共享投递校验通过，并从升级前备份回滚到 `2.265.0-dev.9f950d17`。首次登录失败未能复现，原因仍未查明。两种存储的跨版本演练使用的旧版本均为候选构建；正式公开基线与托管升级仍单独验收。

### 批量清除邮箱密码

批量预览与执行已接入实例管理员会话，管理 HTTP 接口达到 72/106。清除前逐邮箱记录操作者 ID，清除后记录撤销的会话数。预览中改动名单会立即撤销旧预览及输入的确认文字。管理菜单与路由读取同一份独立会话页面清单，邮箱身份无法被误判为实例管理员。验证项包含独立通行密钥、邮箱及域委派拒绝、清除后旧密码失效与 agent key 继续有效、审计不可用时保留原密码。


远端实际 HTTP 测试验证密码清除前的审计存储不可写时返回 503，原密码状态和邮箱会话均保留；审计恢复后完成清除，数据与审计记录中的操作人都是具名实例管理员 ID。界面全量 246 个文件、1709 项测试通过。监控页改动在 Chromium 与 WebKit 的 390px、2160px 布局检查全部通过。

权限组迁移核对中发现，既有成员授权按邮箱地址忽略大小写，旧版移除却只删除完全匹配的拼写，两种入口（REST、MCP）各自执行写入。新写入统一使用主地址的小写表示，撤销时在一个 SREM 中移除所有等价的历史拼写。组内权限整组替换使用原子写入，避免并行更新产生两次授权的并集。权限组的 HTTP 迁移还须覆盖不存在的组 ID、成员实际存在、内建组保护及旧授权的迁移边界。另须核对 Kevy 无持有人会话删除在新用户并发取得会话时的所有权检查。


### 诈骗举报审核与旧邮箱权限

审核待处理举报、确认撤回、驳回三项已迁到实例管理员会话，累计 75/106。邮箱用户依然可举报并查看自己的处理结果。历史超级邮箱发起举报也按普通读者处理。两个不同收件人的真实 HTTP 回归验证了单人举报进入待审、驳回保留另一人的副本、确认撤回一份，以及两个决定均有意图审计。权限回归覆盖邮箱令牌、域委派和缺少 CSRF 的写入。前端构建与 55 项相关用例通过。

权限组在四分片嵌入存储上的整组替换已通过回归（同组共 8 项）。PostgreSQL 开发包重复升级演练在停掉共享 Kevy 后等待 IMAP 临时拒绝时超过 10 秒，尚待查明。先前成功的一次与这次超时分别保留记录。

### 无主会话清理与旧权限覆盖核查

无主会话列表和删除已接入实例管理员会话，累计 77/106。确认删除的意图先写审计；审计不可写时返回 503，原会话保留。实际 HTTP 验证覆盖独立认证、域委派与邮箱凭据拒绝、缺少 CSRF、保留有人持有的会话、成功删除和重复删除。Kevy 的删除事务持有全部分片的写锁，核对完整消息集合、会话成员与消息归属索引，并保留对旧格式行的检查。7 项存储回归包含预检时不存在的新读者、只存在消息归属行以及数量相同但成员改变的消息索引。

旧版 Web API 接受任意 JSON 并存入共享存储，fastcore 的授权读取账号权限和共享权限组，PostgreSQL 另从 SQL 的 account_permission_overrides 表读取。不能把旧 Web API 返回 204 当成权限已经生效的证据。两个主机引导入口增加 inventory-web-overrides，可在隔离副本统计两种历史载荷的授予、拒绝、特权及异常记录。恢复和迁移不得直接激活此类记录；有效授权及撤权仍分别在协议入口验收。

邮件审计元数据的 REST 列表、REST 详情与 MCP 列表统一返回空 snippet。真实 HTTP 与 MCP 回归用独立于主题的正文片段核对三个响应均不含该片段，并验证审计事实。临时正文授权、撤销和旧身份入口的迁移继续单独验收。

冻结开发包的 PostgreSQL 复测通过了共享存储停机时的协议拒绝，并完成升级及从升级前备份回滚。原先的 10 秒超时仍保留为一次未定位的故障。冻结提交 009f7b06 的双浏览器四项页面加载检查通过。改为连续点击全部管理菜单后发现，进入旧管理页会丢掉独立管理会话的菜单项；修复让旧页面根据真实会话决定菜单可见性，各操作仍由服务端校验。

服务代发的冷恢复测试在独立 SMTP 接收端拒绝了邮件头。源码核对发现，输入已带尖括号的父 Message-ID 会再次被包裹，破坏 In-Reply-To 与 References。已修正共用邮件生成函数，兼容带括号和裸 ID；端到端检查分别核对显示名、发件地址、收件地址和两个线程头。

修复后的 Chromium 和 WebKit 均从菜单依次点击全部 25 个服务器页及 15 个设置页，390、1024、2160 像素六组全部通过；测试同时检查双会话菜单项、标题和正文边界、长主题的内容宽度以及页面横向溢出。样本使用模拟 API。最新邮件生成器的四项回归通过，其中实际 RFC 5322 字节包含正确显示名、In-Reply-To 和 References。两个实际引导程序在远端从同一真实 Kevy 卷重启并运行只读权限覆盖清点成功。冻结提交 faa4e7f2 的 Linux 全量发布检查已以状态 0 结束，fb804913 的 Web 全量 246 个文件 1709 项通过。1eab3fd6 已送全量与两种存储的安装包验收。

### 模拟邮件管理与剩余 HTTP 入口

模拟邮件用量查询及全局设置写入已迁入实例管理会话。实际 HTTP 测试覆盖域委派拒绝、缺少 CSRF、无效保留天数、审计不可写时拒绝且保留原值、写入成功及审计中的操作人 ID。邮箱自己的测试命名空间继续使用邮箱身份。页面依据当前邮箱身份决定能否打开跨邮箱命名空间。

重新对照服务端注册与 OpenAPI 后有 79/106 项声明独立管理会话。剩余 27 项为账号权限覆盖 2 项、邮件审计 5 项、邮件组 7 项、全局导出 1 项、权限组及权限目录 10 项、掩码提交记录和已删除团队备注各 1 项。该统计只含 HTTP 管理清单。

模拟邮件改动的 Web 生产构建与 58 项相关测试通过。Chromium 和 WebKit 在 390、1024、2160 像素宽度下依次浏览全部 40 个服务器与设置页面，6 组通过。浏览器使用模拟 API；后端权限另在真实 HTTP 环境验证。

掩码 SMTP 提交记录迁入实例管理会话，累计 80/106。披露账号、掩码前缀和客户端 IP 前要求近期通行密钥验证，先记管理身份和返回条数；审计失败则不返回数据。远端真实 HTTP 验证涵盖过期认证、域委派、旧超级邮箱、审计失败和成功读取。密码管理器创建掩码的原有集成用例仍通过。

权限组 ID 分配在嵌入式存储和网络 Kevy 均已验证。恢复的计数器若指向现有组、残留成员集或残留权限集，创建将失败，现有数据保留。之后分配的新 ID 对应空组。

新增权限组成员和替换权限集时，要求同一事务核实父组行和组 ID。组行缺失、损坏或 ID 不一致时拒绝写入。独立的 Kevy 服务和嵌入式存储均已验证，读侧忽略 ID 与存储字段不一致的组。

按生产 2.264.1 概览截图再验中文布局。独立管理登录的页面框现在铺满视口；收信与发信在宽屏并排、窄屏上下排列，最近改动沿用统一管理表格。用与截图相同的 22 个账号、14 个日期和每日通知计数构造隔离样本。Chromium 和 WebKit 各验 390px 独立登录、2160px 独立登录和 2160px 双会话，6 项通过；校验三渠道总数、14 行日期与中文表头的实际行数、页面宽度，并核看宽窄屏截图。该轮前端生产构建及 60 项相关测试通过。权限组详情能展示未列在目录中的历史权限，读取失败时显示可重试错误并收起编辑控件；目录等相关测试 67 项通过。生产仍使用原有界面。

中文目录以有数据的样本连续切换域名、账号、别名、邮件组和权限组，并展开两类成员列表。人工核看 390px WebKit 截图发现，表格滚到右侧的操作列时，行内编辑器跟着向左移出了视口。修正在公共表格内按可视区宽度定位展开内容，保留列表列的横向滚动。两类组共用成员编辑器，邮件组读取失败可重试。修复后 Chromium 与 WebKit 的 390、1024、2160px 六组均通过，测试要求完整成员地址进入视口，并重新核看手机截图。此组布局检查使用模拟数据。冻结提交 1e70241e 的前端全量 1710 项通过；1eab3fd6 的 Linux 全量发布检查退出状态为 0。

权限组成员名指向不存在的邮箱时，两种核心的有效权限查询均返回未找到。真实 HTTP 授权测试和 PostgreSQL、fastcore 两端契约对照通过。读取已删除团队备注改用实例管理员会话及近期通行密钥，披露前写入具名管理员 ID。远端使用真实备注验证了邮箱凭据无法读取、审计失败时不返回正文、读取成功时能看到原文且审计不含正文。域委派及过期认证拒绝也通过真实 HTTP 测试。当前管理 HTTP 清单为 81/106。

单邮箱会话元数据导出使用独立实例管理会话及近期认证，披露前记录操作者、目标邮箱、实际行数；返回 JSONL 并禁止缓存。真实 HTTP 验证旧超级邮箱、域委派及过期认证均不能访问，审计写入失败时拒绝返回数据；成功导出的一行包含主题、不含邮件或团队备注正文。显式零行返回空文件，避免核心分页把零解释为默认页大小。根据路由、权限表和 OpenAPI 重新生成逐方法清单，累计 82/106 项，剩余账号覆盖 2 项、邮件审计 5 项、邮件组 7 项、权限组与权限目录 10 项。

外发队列使用 14 条历史失败记录核看中文深色页面。旧记录的信封可能已清理，桌面展示任务编号、状态、失败时间和完整原因，仍有收发件人的记录保留相应列。手机队列与账号使用同一可展开的记录列表。远端生产构建、246 个文件共 1711 项前端测试通过。Chromium 与 WebKit 在 390px、2160px 的队列表现及五个目录页的三种宽度切换共 10 项通过，另核看 WebKit 的宽屏和手机截图。

邮件组切换团队收件箱已接入实例管理员会话，清单为 83/106。操作先记审计意图，成功后记操作者 ID；缺少 CSRF、域委派和旧邮箱凭据均被拒绝，审计故障保留原设置。开关在事务中更新已有组，避免与删除并发时重新写回旧行。新建邮件组及初始成员在同一事务发布，恢复后的计数器撞到现有组、残留成员或待清理团队时拒绝复用 ID。组地址查找、代发枚举、HTTP 和 MCP 列表对照哈希字段与记录 ID。远端嵌入式存储 6 项测试通过；真实 Kevy 上的删除保留、即时清理、同址新建、认证、模拟邮件设置及团队备注等 7 个 HTTP/MCP 测试程序通过。

队列、DMARC 和模拟邮件页已用填充数据在 Chromium、WebKit 各验 390px、2160px，12 项通过。逐图检查了 WebKit 的 DMARC 来源、报告明细和模拟邮件设置保存状态。队列与 DMARC 共用宽屏表格和窄屏可展开记录列表，DMARC 与模拟邮件共用统计数字组件。模拟邮件用例验证保存请求携带 CSRF、保留天数从 3 改为 7 后重新读取且保存按钮禁用。该轮生产构建通过，前端单测 1711 项通过。

邮件组目录和成员读取已迁入独立实例会话，OpenAPI 同步为真实的 items 对象。当前管理 HTTP 清单中 85/106 个操作使用独立管理会话。远端三个真实 HTTP/MCP 集成测试通过，覆盖邮箱管理员读取被拒、实例管理员读取成员、删除后目录与成员的结果。邮件组的创建、删除、增减成员以及 MCP 管理授权仍需迁移。

冻结版本 1eab3fd6 的 Kevy 冷安装演练通过了邮件协议、DKIM、通讯录和日历的部分检查，随后在清除密码处收到 401。验收脚本已改为由实例管理员清除密码、由配置的邮箱签发人发恢复码。新候选 daf16bb7 已开始构建两种存储后端的验收镜像。

邮件组创建、删除、增减成员均改用实例管理会话。HTTP 管理清单为 89/106。写入前须记录具名操作意图，真实 HTTP 验证了域委派、缺少 CSRF 和审计不可写时的拒绝，以及有效实例会话的创建、修改、删除和保留期。旧 MCP 工具仍有自己的邮箱授权入口，操作人按实际调用者记录，独立的 MCP 管理授权仍属发布条件。

创建邮件组时原子检查地址冲突，大小写不同的同名地址返回 409。对于已经存在的重名地址，目录保留两行供修复，投递查找报错，两个组的成员都不能从该地址继承代发权。嵌入式存储 7 项及涉及真实 HTTP/MCP 的 8 个集成用例均通过。邮箱账号和邮件组创建表单已共用字段布局；新前端生产构建及相关单测 70 项通过。

逐图检查 WebKit 的邮件组创建表单后，统一了标准下拉框与文本框在 Safari 的可见高度，六个管理列表在首次新建记录时收起空表头或空搜索提示。第二轮 Web 生产构建、1711 项前端测试、Chromium 和 WebKit 的 12 项目录浏览及表单用例通过。宽屏为两列字段，手机单列；浏览器还验证回车提交及实际显示高度。浏览器使用模拟 API，后端写入另在真实 HTTP 中验证。

Linux 全量回归在 b5fb3c50 暴露了一项把孤立组成员当作有效邮箱的旧测试。新回归分别验证仅有组成员记录时 404、存在邮箱但没有自身权限记录时继承组授权。同时修正 fastcore 队列和 Sieve 审查中的代发判断：缺少邮箱记录时连同名发件地址和残留显式授权均拒绝。三项 HTTP 权限回归与一项队列授权回归通过。

权限组目录、成员、组权限及可用权限目录四个读接口加入独立实例会话。REST 和 MCP 的权限组目录按实际存储字段匹配组 ID，只展示有效行，保留原始行字段。权限组存储的 8 项测试、真实目录读写用例，以及覆盖整张管理路由表的 3 项测试通过。当前 93/106 个管理 HTTP 操作声明独立管理会话；待迁移为权限组写入 6 项、邮件审计 5 项和账号权限覆盖 2 项。

权限组创建与删除改用独立实例会话，审计意图先于实际变更。删除事务同时移除目录行、权限集和成员集；遇到内置组、损坏的 JSON、ID 不匹配或无法判定的内置标志时保留原记录。远端验证包括内置组删除拒绝、普通组删除、邮箱凭据拒绝、CSRF 与域委派拒绝、审计故障及具名操作者。106 个 HTTP 操作中已迁入 95 个。

权限组权限替换（PUT 和兼容 POST）、增减成员已绑定独立实例管理会话。存储事务核对组身份及原有权限。旧版特权只能保留或移除，仍带旧特权的组不能加入新成员。内置组只读。成员新增核对有效邮箱，移除支持历史大小写。106 个 HTTP 操作中 99 个已声明独立管理会话。远端通过 10 项存储测试和 8 项真实 HTTP/MCP 集成测试，包括邮箱会话、域委派、CSRF、审计故障和历史权限撤销。

服务器菜单 25 个入口和设置菜单 15 个标签已在 390、1024、2160px 核对共同的页头和正文边界。目录浏览器套件 36 项通过。原尺寸截图复核发现，手机概览的推送和审计表仍需横滑。两处改用共用的可展开记录列表后，另跑 Chromium、WebKit 的概览与权限组用例 10 项通过，前端生产构建及 1711 项单测通过。概览使用与反馈截图数值相同的测试数据；线上验收仍须在生产切换后执行。

账号权限覆盖的读取和写入已迁入独立实例管理会话，覆盖策略按主体和邮箱的稳定 ID 保存。提交 `372c24e0` 的真实 HTTP 用例验证了在已登录邮箱上禁用读写、恢复读写，以及三次有效写入各自产生一条请求记录和一条完成记录。两种记录均核对了操作者和目标主体。Chromium 和 WebKit 分别在 390px 和 2160px 完成修改、保存和回读，4 项通过。管理操作已迁移 101/106，余下 5 项为邮件审计。并发编辑及邮箱删除重建期间的过期表单写入仍需单独验证。

邮件阅读视图提交 `5b5335bc` 已在 Chromium 和 WebKit 用只有 HTML 正文的邮件验收。用例包含普通段落中的局部粗体、链接、表格、Rust 代码、Mermaid 流程图及饼图，覆盖默认渲染、左原文右渲染、原文三种状态。前端生产构建和 1713 项单测通过。本次浏览器验收使用测试邮件。

冻结候选 `daf16bb7` 在空卷上分别恢复了 Kevy 和 PostgreSQL 两种安装。还原开始到验证邮箱用时 67.32 秒和 69.46 秒，到确认恢复后的邮件交换用时 77.89 秒和 83.42 秒。演练核对原收件箱 UIDVALIDITY、消息 UID、投递数据、现有 Web 会话及备份时尚待外发的回复；PostgreSQL 另比对各邮箱的邮件清单、标志和 Maildir 引用。这组数据属于上述冻结镜像；正式发布候选仍需按实际版本演练。

提交 `60b96ad6` 的邮箱权限保存按原邮箱身份和原权限版本原子比较。远端真实 HTTP 验证同时保存的一对请求分别得到 204、409，保存结果和成功请求一致。使用零天保留期走完删除、清理及同地址重建后，旧表单返回 409，新邮箱设置保持初始值。两个宽度的 Chromium 和 WebKit 验证了冲突提示、保留草稿和刷新后的权限回读。

邮件审计的邮箱目录、会话列表、单个会话元数据现要求近期通行密钥认证的具名实例管理员；列表及详情按目标邮箱的稳定 ID 记录访问，返回前重新核对邮箱身份。元数据没有正文预览。Linux 真实 HTTP 验证了具名审计记录、邮箱超级管理员和仅发信凭据的拒绝，以及审计存储不可写时拒绝返回数据。管理 HTTP 操作已迁移 104/106。读取会话正文和下载原始邮件两项，以及 MCP 的审计授权，仍需单独验收。

邮件审计的最后两项 HTTP 操作已迁移。真实邮件测试验证了授权范围、同一管理员的会话隔离、过期与撤销、原件字节一致性，以及审计日志故障时拒绝返回正文。管理 MCP 已验证会话列表和获授权的正文读取。Chromium 与 WebKit 验证了填写理由、显示正文、下载原件和撤销后移除正文。

### 安装所有权移交的设计与验收

现有安装记录保存创始人的 ID 和用户名。管理员目录按该用户名直接返回创始人，退休操作也按该名字拒绝；恢复包绑定创始人 ID，管理登录的初始化状态另有一处按创始人用户名查询因素。这四条路径必须随所有权功能一起核对。

1. 保留创始人的历史记录。单独存储当前所有者的管理员 ID 和所有权修订号。旧安装读取时以创始人为第一任所有者。目录、恢复、管理界面和主机工具从同一处解析当前所有者。移交后可以按 ID 退役原所有者，包括创始人；重用用户名产生新的主体 ID。
2. 在管理界面展示当前所有者、候选接收人和恢复材料状态。当前所有者用近期通行密钥确认发起，选定已登记通行密钥的具名实例管理员。接收人用自己的近期认证会话接受。请求绑定安装 ID、双方 ID、所有权修订号和失效时间。待接受期间允许发起人取消，并允许接收人拒绝。
3. 接收人须先确认能使用自己的恢复材料。正式切换时以同一事务核对上述条件、接收人仍然有效、恢复包代次和当前所有者身份，写入新所有者、替换恢复包、作废旧会话及在途恢复凭据，并记录双方 ID 的审计事实。两人同时接受、同一请求重试、候选人退役或审计写入失败，都须有确定结果。托管存储失败时原所有者继续可用，密文写入和确认有明确的重试步骤。
4. 两种后端各从旧安装备份起跑。实际用两把不同通行密钥交接，再用新所有者的恢复材料在隔离恢复卷恢复；验证旧恢复材料及旧会话失效、原所有者可退役、同名新建不能获得旧权限，并确认双方邮箱收发保持正常。生产交接只登记 SecretStore 引用和实际验证结果。

运维监控的五个 MCP 工具已移至独立管理会话。远端真实 daemon 验证了状态及历史读取、设置和解除静音、开始、延长及结束维护。审计与运维历史记录了具名管理员 ID；已确认密码的邮箱管理员无法调用这些工具，伪造操作人及无效的静音时长被拒绝。清单现在按传输列出 128 个邮箱入口和 7 个管理入口，其中两个同名邮箱审计入口只返回迁移提示。

外发队列的 7 个 MCP 工具及登录记录、审计日志的 2 个工具已迁入独立管理会话。真实 HTTP/MCP 测试验证了邮箱超级管理员被拒绝、队列仅返回投递元数据、按时投递列表保留 Unix 时间、解除暂停、登录来源筛选和审计条数上限的零值。等待重试的投递只入队一次，终止投递重试返回未入队且保留失败记录。另复验了邮件正文限时授权与真实运维 daemon。工具清单由路由和处理函数生成。

账号登录审批改用从发信请求起算的十分钟冷却。缺少有效审批收件人时放弃本次预留，配置恢复后可以立即重新请求。真实 HTTP 测试还验证了并发请求只产生一封发给超级管理员的邮件、错误密码不发码、验证码绑定请求 IP、已有会话可用、使用过的验证码不能再次核销。

管理员目录已把最初引导时的管理员作为普通稳定 ID 条目一次性导入。实例的历史创始记录仍用于核对身份。真实存储上四个并发读取者均看到同一个创始人，已从旧目录退休的管理员没有重新出现；重复创建读回原有 ID，直接退役当前创始人被拒绝。安装测试 6 项和恢复包测试 1 项通过。这轮目录迁移为后续双方确认和恢复包切换提供了稳定的管理员 ID。

所有权移交的存储、管理 HTTP、主机工具和 Web 界面已接入。真实共享存储测试通过，两个独立通行密钥的 HTTP 测试验证了接收人接受后原管理会话失效、邮箱会话保留。Chromium 和 WebKit 已验证发起、填写证明、接受的界面流程。两种后端的自托管安装、加密恢复包和冷恢复联合演练仍待本候选实测，生产尚未部署。

2026-12-04 管理 MCP 验收：域名与别名、运行配置与灰名单、邮件组与组员均已迁至具名管理员入口。远端验证了 REST 与 MCP 的目录一致性、配置修改者和重置后元数据清理、组员 ID 的数字与字符串兼容、组删除后团队状态的保留，以及旧邮箱管理员的拒绝路径。旧提交 4d3bbcdc 已通过 Linux 全量检查。76b0c101 的全量检查发现服务同意集成测试仍用历史安装记录构造管理员；8a7ad023 改为读取当前所有者，并重新发起检查。当前清单由实际路由生成，列出 99 个邮箱工具入口和 36 个管理工具入口。密码重置和密钥元数据工具的独立验收及生产部署尚待完成。

2026-12-04 公开依赖抽验（dd3b8664）。匿名从 npm 下载网页控件包 @goliapkg/gds 2.2.0，计算的 SHA-512 与 web/bun.lock 及公开元数据一致。匿名从 static.crates.io 下载 Cargo.lock 中全部 26 个 kevy 系列注册包，各包的 SHA-256 均与锁文件一致。最终源码归档仍需在无内部凭据和缓存的环境完成整套安装。
