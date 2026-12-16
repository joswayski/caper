package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.model.*
import chat.caper.android.ui.*

/** A role's color as a Compose color, or null without one. */
internal fun roleColor(rgb: Int?): Color? = rgb?.let { Color(0xFF000000.toInt() or (it and 0xFFFFFF)) }

@Composable private fun rememberPermissionCatalog(): PermissionCatalog {
    val context = LocalContext.current
    return remember(context) { PermissionCatalog.load(context) }
}

/** A role's dot: its color, or a hairline ring without one. */
@Composable private fun RoleDot(rgb: Int?, size: Int = 12) {
    val color = roleColor(rgb)
    Box(Modifier.size(size.dp).then(if (color != null) Modifier.background(color, CircleShape) else Modifier.border(1.dp, TextMuted, CircleShape)))
}

/**
 * Space settings' Roles (docs/media.md "Space permissions"): highest first, `@everyone` last. With Manage roles,
 * roles below your highest role (all for the owner) can be created, edited, reordered and deleted; the rest are read-only.
 */
@Composable internal fun RolesSection(state: AppUiState, detail: SpaceDetail, viewModel: CaperViewModel) {
    val catalog = rememberPermissionCatalog()
    val canManage = state.spaceBits.holds(Permission.MANAGE_ROLES)
    val rank = detail.rankOf(state.account?.id)
    var editing by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var creating by remember(detail.space.id) { mutableStateOf(false) }
    var error by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var moving by remember(detail.space.id) { mutableStateOf(false) }
    // Counts only when every member is listed (large spaces page their members).
    val counted = (detail.memberCount ?: detail.members.size) <= detail.members.size
    val ordered = detail.roles.filter { !it.everyone }
    fun editable(role: SpaceRole) = canManage && (role.everyone || role.position < rank)
    fun move(index: Int, by: Int) {
        val ids = ordered.map { it.id }.toMutableList()
        val other = index + by
        if (other !in ids.indices) return
        ids[index] = ids[other].also { ids[other] = ids[index] }
        moving = true; error = null
        viewModel.orderRoles(ids, { moving = false }) { error = it; moving = false }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Roles", Modifier.weight(1f), fontSize = 13.sp, fontWeight = FontWeight.Bold)
        if (canManage) Button({ creating = true }, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
            Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(16.dp)); Spacer(Modifier.width(6.dp)); Text("Create role")
        }
    }
    Text("People get every permission of each role they hold. Higher roles outrank lower ones.", color = TextMuted, fontSize = 11.sp)
    detail.roles.forEach { role ->
        key(role.id) {
            val index = ordered.indexOfFirst { it.id == role.id }
            val canEdit = editable(role)
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                .clickable(role = Role.Button, onClickLabel = if (canEdit) "Edit role" else "View role") { editing = role.id }
                .padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                RoleDot(role.color)
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(if (role.everyone) "@everyone" else role.name, color = roleColor(role.color) ?: Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val count = if (counted && !role.everyone) detail.members.count { role.id in it.roleIds } else null
                    val meta = listOfNotNull(count?.let { "$it ${if (it == 1) "member" else "members"}" }, "Everyone in the space".takeIf { role.everyone }, "Read-only".takeIf { !canEdit && canManage })
                    if (meta.isNotEmpty()) Text(meta.joinToString(" · "), color = TextMuted, fontSize = 10.sp)
                }
                // Up and down only between two roles you can both edit.
                if (canManage && !role.everyone) {
                    val up = index > 0 && editable(ordered[index - 1]) && canEdit
                    val down = index < ordered.lastIndex && editable(ordered[index + 1]) && canEdit
                    IconButton({ move(index, -1) }, enabled = up && !moving) {
                        Icon(painterResource(R.drawable.lucide_chevron_up), "Move ${role.name} up", Modifier.size(16.dp), tint = if (up) TextMuted else TextMuted.copy(alpha = 0.3f))
                    }
                    IconButton({ move(index, 1) }, enabled = down && !moving) {
                        Icon(painterResource(R.drawable.lucide_chevron_down), "Move ${role.name} down", Modifier.size(16.dp), tint = if (down) TextMuted else TextMuted.copy(alpha = 0.3f))
                    }
                }
            }
        }
    }
    error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
    if (creating) CreateRoleDialog(catalog, viewModel, { creating = false }) { created -> creating = false; editing = created.id }
    editing?.let { id ->
        // Follows the reloaded copy; closes once the role is gone.
        val role = detail.roles.firstOrNull { it.id == id }
        if (role == null) LaunchedEffect(id) { editing = null }
        else key(id) { RoleEditorDialog(role, catalog, editable(role), state.spaceBits, viewModel) { editing = null } }
    }
}

/** Create role: blank, or from the Admin / Moderator / Read-only admin templates in permissions.json. */
@Composable private fun CreateRoleDialog(catalog: PermissionCatalog, viewModel: CaperViewModel, close: () -> Unit, created: (SpaceRole) -> Unit) {
    var name by remember { mutableStateOf("") }
    var template by remember { mutableStateOf<RoleTemplate?>(null) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    CaperDialog("Create role", close, busy = saving, description = "Start from a template or a blank role. You can change everything later.") {
        @Composable fun Choice(label: String, description: String, chosen: Boolean, pick: () -> Unit) {
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                .border(1.dp, if (chosen) TerracottaBorder else Border, MaterialTheme.shapes.small)
                .background(if (chosen) TerracottaWash else Color.Transparent, MaterialTheme.shapes.small)
                .clickable(role = Role.RadioButton, onClick = pick).semantics { selected = chosen }
                .padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(label, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    Text(description, color = TextMuted, fontSize = 11.sp)
                }
                RadioButton(chosen, null)
            }
        }
        Choice("Blank role", "No permissions beyond @everyone's.", template == null) { template = null }
        catalog.templates.forEach { option -> Choice(option.name, option.description, template == option) { template = option } }
        OutlinedTextField(name, { name = it.take(100); error = null }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text("Role name") }, placeholder = { Text(template?.name ?: "New role") })
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, enabled = !saving, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button({
                if (template == null && name.isBlank()) { error = "Enter a role name."; return@Button }
                saving = true; error = null
                viewModel.createRole(name, null, if (template == null) 0L else null, template?.key, { saving = false; created(it) }) { error = it; saving = false }
            }, enabled = !saving, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel("Create role", "Creating…", saving) }
        }
    }
}

/**
 * A role's name, color and permission toggles (grouped Space and Channels, with permissions.json's labels).
 * Read-only unless [editable]; toggles for bits the viewer ([viewerBits]) doesn't hold stay disabled.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable private fun RoleEditorDialog(role: SpaceRole, catalog: PermissionCatalog, editable: Boolean, viewerBits: Long, viewModel: CaperViewModel, close: () -> Unit) {
    var name by remember { mutableStateOf(role.name) }
    var color by remember { mutableStateOf(role.color) }
    var bits by remember { mutableLongStateOf(role.bits) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmingDelete by remember { mutableStateOf(false) }
    val dirty = name.trim() != role.name || color != role.color || bits != role.bits
    val title = if (role.everyone) "@everyone" else role.name
    CaperDialog(title, close, wide = true, busy = saving,
        description = if (editable) null else "You can only change roles below your highest role.",
        footer = if (editable) { {
            Row(Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                error?.let { Text(it, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) } ?: Spacer(Modifier.weight(1f))
                OutlinedButton({ name = role.name; color = role.color; bits = role.bits }, enabled = dirty && !saving, shape = MaterialTheme.shapes.small,
                    border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) { Text("Reset") }
                Spacer(Modifier.width(8.dp))
                Button({
                    if (!role.everyone && name.isBlank()) { error = "Enter a role name."; return@Button }
                    saving = true; error = null
                    viewModel.updateRole(role, name.takeIf { !role.everyone && it.trim() != role.name }, color, bits.takeIf { it != role.bits },
                        { saving = false }) { error = it; saving = false }
                }, enabled = dirty && !saving, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel("Save changes", "Saving…", saving) }
            }
        } } else null,
    ) {
        if (!role.everyone) {
            OutlinedTextField(name, { name = it.take(100) }, Modifier.fillMaxWidth(), enabled = editable, singleLine = true, label = { Text("Role name") })
            Text("Color", fontSize = 13.sp, fontWeight = FontWeight.Bold)
            Text("Members show their highest colored role's color on their name.", color = TextMuted, fontSize = 11.sp)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                (listOf<Int?>(null) + ROLE_COLORS).forEach { option ->
                    val chosen = option == color
                    Box(Modifier.size(40.dp).clip(CircleShape)
                        .border(2.dp, if (chosen) TerracottaBright else Color.Transparent, CircleShape)
                        .clickable(enabled = editable, role = Role.RadioButton) { color = option }
                        .semantics { selected = chosen; contentDescription = if (option == null) "No color" else "Color #%06X".format(option) },
                        contentAlignment = Alignment.Center) { RoleDot(option, 24) }
                }
            }
        } else Text("Every member holds @everyone. Its permissions are the starting point for everyone in the space.", color = TextMuted, fontSize = 12.sp)
        listOf("Space" to catalog.spacePermissions, "Channels" to catalog.channelPermissions).forEach { (heading, permissions) ->
            HorizontalDivider(color = Border)
            Text(heading, fontSize = 13.sp, fontWeight = FontWeight.Bold)
            permissions.forEach { info ->
                val on = bits.holds(info.value)
                // You can only grant (or take away) bits you hold yourself.
                val enabled = editable && viewerBits.holds(info.value) && !saving
                Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                    .toggleable(on, enabled = enabled, role = Role.Switch) { bits = if (it) bits or info.value else bits and info.value.inv() }
                    .padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(info.label, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = if (enabled || !editable) Text else TextMuted)
                        Text(info.description, color = TextMuted, fontSize = 11.sp)
                    }
                    Spacer(Modifier.width(12.dp))
                    Switch(on, null, enabled = enabled, colors = caperSwitchColors())
                }
            }
        }
        if (editable && !role.everyone) {
            HorizontalDivider(color = Border)
            OutlinedButton({ confirmingDelete = true }, enabled = !saving, shape = MaterialTheme.shapes.small,
                colors = ButtonDefaults.outlinedButtonColors(contentColor = ErrorText), border = BorderStroke(1.dp, Danger)) {
                Icon(painterResource(R.drawable.lucide_trash_2), null, Modifier.size(16.dp)); Spacer(Modifier.width(8.dp)); Text("Delete role")
            }
        }
    }
    if (confirmingDelete) ConfirmDialog("Delete ${role.name}?", "Everyone who holds it loses its permissions, and its channel permissions are removed. This cannot be undone.",
        "Delete role", saving, { confirmingDelete = false }, error = error, focusCancel = true) {
        saving = true; error = null
        viewModel.deleteRole(role, { saving = false; confirmingDelete = false; close() }) { error = it; saving = false }
    }
}

/** A member's roles (Manage roles): checkboxes for the roles below your highest; the rest show as they are. */
@Composable internal fun MemberRolesDialog(member: Member, detail: SpaceDetail, state: AppUiState, viewModel: CaperViewModel, close: () -> Unit) {
    val rank = detail.rankOf(state.account?.id)
    val canManage = state.spaceBits.holds(Permission.MANAGE_ROLES)
    var chosen by remember(member.id) { mutableStateOf(member.roleIds.toSet()) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val roles = detail.roles.filter { !it.everyone }
    CaperDialog("Roles for ${member.displayName}", close, busy = saving) {
        if (roles.isEmpty()) Text("This space has no roles yet.", color = TextMuted, fontSize = 12.sp)
        roles.forEach { role ->
            val enabled = canManage && role.position < rank && !saving
            val on = role.id in chosen
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                .toggleable(on, enabled = enabled, role = Role.Checkbox) { chosen = if (it) chosen + role.id else chosen - role.id }
                .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Checkbox(on, null, enabled = enabled)
                Spacer(Modifier.width(8.dp))
                RoleDot(role.color)
                Spacer(Modifier.width(8.dp))
                Text(role.name, Modifier.weight(1f), color = if (enabled) roleColor(role.color) ?: Text else TextMuted, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(close, enabled = !saving, shape = MaterialTheme.shapes.small, colors = neutralTextButtonColors()) { Text("Cancel") }
            Spacer(Modifier.width(8.dp))
            Button({
                saving = true; error = null
                // In space order; roles at or above your rank are left as they were by the server.
                viewModel.setMemberRoles(member, roles.map { it.id }.filter { it in chosen }, { saving = false; close() }) { error = it; saving = false }
            }, enabled = canManage && !saving && chosen != member.roleIds.toSet(), shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { PendingLabel("Save", "Saving…", saving) }
        }
    }
}

/** One channel bit's overwrite state. */
private enum class OverwriteState(val label: String) { DENY("Deny"), INHERIT("Inherit"), ALLOW("Allow") }

/**
 * Channel settings' Permissions: the channel's overwrites (`@everyone`, then roles, then members) with a deny /
 * inherit / allow control per channel bit, Add role or member, and a Make read-only preset. Changes save at once.
 * View settings or Manage roles to see; Manage roles to change.
 */
@Composable internal fun ChannelPermissionsSection(state: AppUiState, channel: Channel, detail: SpaceDetail, viewModel: CaperViewModel) {
    val catalog = rememberPermissionCatalog()
    val canEdit = state.spaceBits.holds(Permission.MANAGE_ROLES)
    val everyoneId = detail.roles.firstOrNull { it.everyone }?.id
    var overwrites by remember(channel.id) { mutableStateOf<List<ChannelOverwrite>?>(null) }
    var added by remember(channel.id) { mutableStateOf<List<ChannelOverwrite>>(emptyList()) }
    var open by remember(channel.id) { mutableStateOf<String?>(null) }
    var saving by remember(channel.id) { mutableStateOf(false) }
    var error by remember(channel.id) { mutableStateOf<String?>(null) }
    var adding by remember(channel.id) { mutableStateOf(false) }
    fun load() = viewModel.loadOverwrites(channel, { overwrites = it }) { error = it }
    LaunchedEffect(channel.id) { load() }
    fun save(type: String, id: String, allow: Long, deny: Long) {
        saving = true; error = null
        viewModel.saveOverwrite(channel, type, id, allow, deny, { saving = false; load() }) { error = it; saving = false }
    }
    val loaded = overwrites.orEmpty()
    // @everyone first, then roles, then members; unsaved additions after them.
    val listed = (loaded + added.filter { new -> loaded.none { it.type == new.type && it.id == new.id } })
        .sortedBy { if (it.type == "role" && it.id == everyoneId) 0 else if (it.type == "role") 1 else 2 }
    Text("Permissions", fontSize = 13.sp, fontWeight = FontWeight.Bold)
    Text("Allow or deny channel permissions for roles and people here; Inherit follows their space roles.", color = TextMuted, fontSize = 11.sp)
    if (canEdit && everyoneId != null) {
        val everyone = loaded.firstOrNull { it.type == "role" && it.id == everyoneId }
        val readOnly = everyone?.denyBits?.holds(Permission.SEND_MESSAGES) == true
        OutlinedButton({
            save("role", everyoneId, (everyone?.allowBits ?: 0L) and Permission.SEND_MESSAGES.inv(), (everyone?.denyBits ?: 0L) or Permission.SEND_MESSAGES)
        }, enabled = !saving && overwrites != null && !readOnly && state.spaceBits.holds(Permission.SEND_MESSAGES),
            shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) {
            Text(if (readOnly) "Read-only for @everyone" else "Make read-only")
        }
        Text("Read-only: @everyone can't send messages. Allow Send messages for the roles that may post.", color = TextMuted, fontSize = 11.sp)
    }
    if (overwrites == null && error == null) Text("Loading permissions…", color = TextMuted, fontSize = 12.sp)
    if (overwrites != null && listed.isEmpty()) Text("No channel permissions. Everyone follows their space roles.", color = TextMuted, fontSize = 12.sp)
    listed.forEach { overwrite ->
        key(overwrite.type, overwrite.id) {
            val role = detail.roles.firstOrNull { overwrite.type == "role" && it.id == overwrite.id }
            val name = when {
                role?.everyone == true -> "@everyone"
                role != null -> role.name
                else -> detail.members.firstOrNull { it.id == overwrite.id }?.displayName ?: overwrite.name.ifEmpty { "Member" }
            }
            val expanded = open == "${overwrite.type}:${overwrite.id}"
            val changed = java.lang.Long.bitCount(overwrite.allowBits or overwrite.denyBits)
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                .clickable(role = Role.Button) { open = if (expanded) null else "${overwrite.type}:${overwrite.id}" }
                .semantics { stateDescription = if (expanded) "Expanded" else "Collapsed" }
                .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (overwrite.type == "role") RoleDot(role?.color) else Icon(painterResource(R.drawable.lucide_users), null, Modifier.size(14.dp), tint = TextMuted)
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(name, color = roleColor(role?.color) ?: Text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(if (changed == 0) "Inherits everything" else "$changed ${if (changed == 1) "permission" else "permissions"} set", color = TextMuted, fontSize = 10.sp)
                }
                DisclosureChevron(expanded, Modifier.size(18.dp))
            }
            if (expanded) Column(Modifier.padding(start = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                catalog.channelPermissions.forEach { info ->
                    val current = when {
                        overwrite.denyBits.holds(info.value) -> OverwriteState.DENY
                        overwrite.allowBits.holds(info.value) -> OverwriteState.ALLOW
                        else -> OverwriteState.INHERIT
                    }
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(info.label, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                            Text(info.description, color = TextMuted, fontSize = 10.sp)
                        }
                        Spacer(Modifier.width(8.dp))
                        TriState(info.label, current, enabled = canEdit && !saving && state.spaceBits.holds(info.value)) { next ->
                            val allow = overwrite.allowBits and info.value.inv() or (if (next == OverwriteState.ALLOW) info.value else 0L)
                            val deny = overwrite.denyBits and info.value.inv() or (if (next == OverwriteState.DENY) info.value else 0L)
                            save(overwrite.type, overwrite.id, allow, deny)
                        }
                    }
                }
                if (canEdit && !(overwrite.type == "role" && overwrite.id == everyoneId)) TextButton({
                    added = added.filter { it.type != overwrite.type || it.id != overwrite.id }
                    if (loaded.any { it.type == overwrite.type && it.id == overwrite.id }) save(overwrite.type, overwrite.id, 0L, 0L)
                }, enabled = !saving, colors = ButtonDefaults.textButtonColors(contentColor = ErrorText)) { Text("Remove $name") }
            }
        }
    }
    if (canEdit) Box {
        val roleChoices = detail.roles.filter { role -> listed.none { it.type == "role" && it.id == role.id } }
        val memberChoices = detail.members.filter { member -> listed.none { it.type == "member" && it.id == member.id } }
        TextButton({ adding = true }, enabled = !saving && overwrites != null && (roleChoices.isNotEmpty() || memberChoices.isNotEmpty()), colors = neutralTextButtonColors()) {
            Icon(painterResource(R.drawable.lucide_plus), null, Modifier.size(14.dp)); Spacer(Modifier.width(6.dp)); Text("Add role or member")
        }
        DropdownMenu(adding, { adding = false }, containerColor = SurfaceRaised, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
            fun add(type: String, id: String, name: String) {
                adding = false
                added = added + ChannelOverwrite(type, id, name = name)
                open = "$type:$id"
            }
            roleChoices.forEach { role ->
                DropdownMenuItem({ Text(if (role.everyone) "@everyone" else role.name, fontSize = 13.sp) }, { add("role", role.id, role.name) },
                    leadingIcon = { RoleDot(role.color) })
            }
            memberChoices.forEach { member ->
                DropdownMenuItem({ Text("${member.displayName} (@${member.username})", fontSize = 13.sp) }, { add("member", member.id, member.displayName) },
                    leadingIcon = { Icon(painterResource(R.drawable.lucide_users), null, Modifier.size(14.dp)) })
            }
        }
    }
    error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
}

/** Deny / Inherit / Allow for one bit: denial in red, allowance in Caper green, inherit neutral. */
@Composable private fun TriState(label: String, value: OverwriteState, enabled: Boolean, change: (OverwriteState) -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    Row(Modifier.clip(shape).border(1.dp, Border, shape)) {
        OverwriteState.entries.forEach { option ->
            val chosen = option == value
            val (wash, tint) = when {
                !chosen -> Color.Transparent to TextMuted
                option == OverwriteState.DENY -> Danger.copy(alpha = 0.18f) to ErrorText
                option == OverwriteState.ALLOW -> TerracottaWash to TerracottaBright
                else -> SurfaceRaised to Text
            }
            Box(Modifier.size(44.dp).background(wash).clickable(enabled = enabled && !chosen, role = Role.RadioButton) { change(option) }
                .semantics { selected = chosen; contentDescription = "${option.label} $label" }, contentAlignment = Alignment.Center) {
                when (option) {
                    OverwriteState.DENY -> Icon(painterResource(R.drawable.lucide_x), null, Modifier.size(16.dp), tint = if (enabled || chosen) tint else tint.copy(alpha = 0.4f))
                    OverwriteState.ALLOW -> Icon(painterResource(R.drawable.lucide_check), null, Modifier.size(16.dp), tint = if (enabled || chosen) tint else tint.copy(alpha = 0.4f))
                    OverwriteState.INHERIT -> Text("/", color = if (enabled || chosen) tint else tint.copy(alpha = 0.4f), fontSize = 15.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

/** Space settings' Audit log (View audit log): newest first, filterable, each change expandable, older pages on demand. */
@Composable internal fun AuditLogSection(detail: SpaceDetail, viewModel: CaperViewModel) {
    val context = LocalContext.current
    val catalog = rememberPermissionCatalog()
    val hour24 = remember(context) { android.text.format.DateFormat.is24HourFormat(context) }
    var entries by remember(detail.space.id) { mutableStateOf<List<AuditEntry>>(emptyList()) }
    var next by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var loaded by remember(detail.space.id) { mutableStateOf(false) }
    var loading by remember(detail.space.id) { mutableStateOf(false) }
    var error by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var open by remember(detail.space.id) { mutableStateOf<String?>(null) }
    var actionFilter by remember(detail.space.id) { mutableStateOf("") }
    var channelFilter by remember(detail.space.id) { mutableStateOf("") }
    var catMenu by remember { mutableStateOf(false) }
    var chMenu by remember { mutableStateOf(false) }
    var generation by remember(detail.space.id) { mutableIntStateOf(0) }
    fun load(before: String?, action: String = actionFilter, channelId: String = channelFilter) {
        val attempt = ++generation
        loading = true; error = null
        viewModel.loadAuditLog(
            before,
            action.ifEmpty { null },
            channelId.ifEmpty { null },
            { page ->
                if (attempt != generation) return@loadAuditLog
                entries = if (before == null) page.entries else (entries + page.entries).distinctBy { it.id }
                next = page.next; loaded = true; loading = false
            },
        ) {
            if (attempt != generation) return@loadAuditLog
            error = it; loading = false
        }
    }
    LaunchedEffect(detail.space.id, actionFilter, channelFilter) {
        entries = emptyList(); next = null; loaded = false; open = null
        load(null, actionFilter, channelFilter)
    }
    Text("Audit log", fontSize = 13.sp, fontWeight = FontWeight.Bold)
    Text("Joins, leaves, and changes to settings, channels, roles, invites and emoji.", color = TextMuted, fontSize = 11.sp)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box {
            val catLabel = AUDIT_CATEGORIES.firstOrNull { it.first == actionFilter }?.second ?: "All events"
            OutlinedButton(
                { catMenu = true },
                enabled = !loading,
                shape = RoundedCornerShape(RadiusControl),
                colors = neutralOutlinedButtonColors(),
                border = BorderStroke(1.dp, Border),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
            ) { Text(catLabel, fontSize = 12.sp) }
            DropdownMenu(catMenu, { catMenu = false }) {
                AUDIT_CATEGORIES.forEach { (key, label) ->
                    DropdownMenuItem(text = { Text(label) }, onClick = { catMenu = false; actionFilter = key })
                }
            }
        }
        if (detail.channels.isNotEmpty()) Box {
            val chLabel = detail.channels.firstOrNull { it.id == channelFilter }?.let { "#${it.name}" } ?: "All channels"
            OutlinedButton(
                { chMenu = true },
                enabled = !loading,
                shape = RoundedCornerShape(RadiusControl),
                colors = neutralOutlinedButtonColors(),
                border = BorderStroke(1.dp, Border),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
            ) { Text(chLabel, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            DropdownMenu(chMenu, { chMenu = false }) {
                DropdownMenuItem(text = { Text("All channels") }, onClick = { chMenu = false; channelFilter = "" })
                detail.channels.forEach { ch ->
                    DropdownMenuItem(text = { Text("#${ch.name}") }, onClick = { chMenu = false; channelFilter = ch.id })
                }
            }
        }
    }
    val filtered = actionFilter.isNotEmpty() || channelFilter.isNotEmpty()
    if (loaded && entries.isEmpty()) Text(if (filtered) "No matching events." else "Nothing has changed yet.", color = TextMuted, fontSize = 12.sp)
    entries.forEach { entry ->
        key(entry.id) {
            val expanded = open == entry.id
            val expandable = entry.changes.isNotEmpty()
            Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                .then(if (expandable) Modifier.clickable(role = Role.Button) { open = if (expanded) null else entry.id }
                    .semantics { stateDescription = if (expanded) "Expanded" else "Collapsed" } else Modifier)
                .padding(horizontal = 8.dp, vertical = 8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(auditSentence(entry), fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        Text(timeLabel(entry.createdAt, hour24), color = TextMuted, fontSize = 10.sp)
                    }
                    if (expandable) DisclosureChevron(expanded, Modifier.size(16.dp))
                }
                if (expanded) entry.changes.forEach { change ->
                    Text(auditChange(change, catalog), Modifier.padding(top = 4.dp), color = TextMuted, fontSize = 11.sp)
                }
            }
        }
    }
    error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
    if (next != null || (error != null && !loaded)) TextButton({ load(if (loaded) next else null) }, enabled = !loading, colors = neutralTextButtonColors()) {
        PendingLabel(if (loaded) "Load more" else "Retry", "Loading…", loading)
    }
}
