package io.mellowmesh.app.ui

import android.Manifest
import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Email
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Place
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import io.mellowmesh.app.R
import io.mellowmesh.app.meshApp
import io.mellowmesh.app.ui.calls.CallScreen
import io.mellowmesh.app.ui.calls.CallsScreen
import io.mellowmesh.app.notify.InAppNotice
import io.mellowmesh.app.ui.board.BoardScreen
import io.mellowmesh.app.ui.chats.ChatsScreen
import io.mellowmesh.app.ui.chats.ConversationScreen
import io.mellowmesh.app.ui.components.CountBadge
import io.mellowmesh.app.ui.components.HelperBlob
import io.mellowmesh.app.ui.components.MeshCard
import io.mellowmesh.app.ui.components.SoundFx
import io.mellowmesh.app.ui.journeys.JourneyScreen
import io.mellowmesh.app.ui.journeys.JourneysScreen
import io.mellowmesh.app.ui.network.NetworksScreen
import io.mellowmesh.core.Journeys
import io.mellowmesh.app.ui.help.HelpScreen
import io.mellowmesh.app.ui.helper.HelperScreen
import io.mellowmesh.app.ui.network.NetworkScreen
import io.mellowmesh.app.ui.network.SpaceEditScreen
import io.mellowmesh.app.ui.network.TeamScreen
import io.mellowmesh.app.ui.plaza.PlazaScreen
import io.mellowmesh.app.ui.roadmap.RoadmapScreen
import io.mellowmesh.app.ui.settings.SettingsScreen
import io.mellowmesh.app.ui.shops.ShopsScreen
import io.mellowmesh.app.ui.teamwork.TeamworkScreen
import io.mellowmesh.app.ui.theme.Mesh
import io.mellowmesh.app.ui.todo.TodoScreen
import io.mellowmesh.app.ui.welcome.WelcomeScreen
import io.mellowmesh.core.Level
import io.mellowmesh.core.Mood
import io.mellowmesh.core.Place
import kotlinx.coroutines.delay

/** Route builders; every free-form argument is URL-encoded. */
object Routes {
    const val PLAZA = "plaza"
    const val CHATS = "chats"
    const val JOURNEYS = "journeys"
    fun journey(slug: String) = "journey/" + Uri.encode(slug)
    const val NETWORKS = "networks"
    const val TODO = "todo"
    const val SHOPS = "shops"
    const val NETWORK = "network"
    const val SETTINGS = "settings"
    const val MAIL = "agent-mail"
    const val EMAIL = "email"
    const val INVITE_AI = "invite-ai"
    const val HELP = "help"
    const val CALLS = "calls"
    fun call(machineId: String, id: String) = "call/" + Uri.encode(machineId) + "/" + Uri.encode(id)
    const val ADD_MACHINE = "add-machine"
    fun conversation(id: String) = "conversation/" + Uri.encode(id)
    fun group(id: String) = "group/" + Uri.encode(id)
    fun helper(id: String) = "helper/" + Uri.encode(id)
    fun board(scope: String) = "board/" + Uri.encode(scope)
    fun roadmap(scope: String) = "roadmap/" + Uri.encode(scope)
    const val TEAMWORK = "teamwork"
    fun space(id: String) = "space/" + Uri.encode(id)
    fun team(id: String) = "team/" + Uri.encode(id)
    const val NEW_SPACE = "new"
}

@Composable
fun AppRoot(
    pendingRoute: String?,
    onRouteConsumed: () -> Unit,
    pendingLink: String?,
    onLinkConsumed: () -> Unit,
) {
    val app = LocalContext.current.meshApp
    val config by app.repo.config.collectAsStateWithLifecycle()
    if (config == null) {
        WelcomeScreen(pendingLink = pendingLink, onLinkConsumed = onLinkConsumed)
    } else {
        MainScaffold(
            pendingRoute = pendingRoute,
            onRouteConsumed = onRouteConsumed,
            pendingLink = pendingLink,
            onLinkConsumed = onLinkConsumed,
        )
    }
}

private data class Tab(val route: String, val label: Int, val icon: ImageVector)

/** Four places: home, talking, the paths Mellows help along, what waits for you. Shops live inside Chats. */
private val Tabs = listOf(
    Tab(Routes.PLAZA, R.string.tab_plaza, Icons.Filled.Home),
    Tab(Routes.CHATS, R.string.tab_chats, Icons.Filled.Email),
    Tab(Routes.JOURNEYS, R.string.tab_journeys, Icons.Filled.Place),
    Tab(Routes.TODO, R.string.tab_todo, Icons.Filled.CheckCircle),
)

private fun NavHostController.goTab(route: String) {
    navigate(route) {
        popUpTo(Routes.PLAZA) { saveState = true }
        launchSingleTop = true
        restoreState = true
    }
}

@Composable
private fun MainScaffold(
    pendingRoute: String?,
    onRouteConsumed: () -> Unit,
    pendingLink: String?,
    onLinkConsumed: () -> Unit,
) {
    val app = LocalContext.current.meshApp
    val nav = rememberNavController()
    val backStack by nav.currentBackStackEntryAsState()
    val current = backStack?.destination?.route
    val home by app.repo.home.collectAsStateWithLifecycle()
    val connected by app.repo.connected.collectAsStateWithLifecycle()

    // Android 13+: ask once for permission to show notifications.
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= 33) permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        app.repo.refreshHome()
    }

    // A pairing link opened while already paired adds another machine.
    var linkToAdd by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(pendingLink) {
        if (pendingLink != null) {
            linkToAdd = pendingLink
            onLinkConsumed()
            nav.navigate(Routes.ADD_MACHINE) { launchSingleTop = true }
        }
    }

    LaunchedEffect(pendingRoute) {
        if (pendingRoute != null) {
            nav.navigate(pendingRoute) { launchSingleTop = true }
            onRouteConsumed()
        }
    }

    // Whisper strips and taps on the shoulder.
    var notice by remember { mutableStateOf<InAppNotice?>(null) }
    LaunchedEffect(Unit) {
        app.interruptions.notices.collect { notice = it }
    }
    LaunchedEffect(notice) {
        val n = notice
        if (n != null && n.level == Level.WHISPER) {
            delay(4000)
            if (notice == n) notice = null
        }
    }

    // Journeys and the sounds of the flow: a chime when a step of a journey
    // is done, a rising pair when something new needs the person.
    val allTasks by app.repo.allTasks.collectAsStateWithLifecycle()
    val pending by app.repo.pendingDecisions.collectAsStateWithLifecycle()
    val everywhere by app.repo.everywhere.collectAsStateWithLifecycle()
    val journeys = remember(allTasks, pending) { Journeys.build(allTasks, pending, emptyMap()) }
    val context = LocalContext.current
    LaunchedEffect(journeys) {
        if (allTasks.isEmpty()) return@LaunchedEffect
        val before = app.store.journeyDone
        val now = journeys.associate { it.slug to it.done }
        if (now.any { (slug, done) -> before[slug]?.let { done > it } == true }) {
            SoundFx.play(context, SoundFx.Cue.STEP_DONE)
        }
        if (now != before) app.store.journeyDone = now
    }
    val needsYouNow = maxOf(everywhere?.needsYou ?: 0, home?.needsYou ?: 0)
    var needsYouHeard by remember { mutableStateOf<Int?>(null) }
    LaunchedEffect(needsYouNow) {
        val heard = needsYouHeard
        if (heard != null && needsYouNow > heard) SoundFx.play(context, SoundFx.Cue.NEEDS_YOU)
        needsYouHeard = needsYouNow
    }

    val showBar = Tabs.any { it.route == current }
    Scaffold(
        containerColor = Mesh.Paper,
        bottomBar = {
            if (showBar) {
                NavigationBar(containerColor = Mesh.Card) {
                    Tabs.forEach { tab ->
                        val badge = when (tab.route) {
                            Routes.TODO -> needsYouNow
                            Routes.CHATS -> home?.conversations?.sumOf { it.unread } ?: 0
                            Routes.JOURNEYS -> journeys.count { it.needsYou }
                            else -> 0
                        }
                        NavigationBarItem(
                            selected = current == tab.route,
                            onClick = { nav.goTab(tab.route) },
                            icon = {
                                Box {
                                    Icon(tab.icon, contentDescription = null)
                                    if (badge > 0) CountBadge(badge, Modifier.align(Alignment.TopEnd).padding(start = 14.dp))
                                }
                            },
                            label = { Text(stringResource(tab.label)) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = Mesh.Ink,
                                selectedTextColor = Mesh.Ink,
                                indicatorColor = Mesh.Paper,
                                unselectedIconColor = Mesh.Ink3,
                                unselectedTextColor = Mesh.Ink3,
                            ),
                        )
                    }
                }
            }
        },
    ) { padding ->
        Box(
            Modifier
                .fillMaxSize()
                .padding(bottom = padding.calculateBottomPadding()),
        ) {
            NavHost(navController = nav, startDestination = Routes.PLAZA, modifier = Modifier.fillMaxSize()) {
                val help = { nav.navigate(Routes.HELP) }
                composable(Routes.PLAZA) {
                    PlazaScreen(
                        onHelp = help,
                        onPlace = { place ->
                            when (place) {
                                Place.TODO_DESK -> nav.goTab(Routes.TODO)
                                Place.SHOPS -> nav.navigate(Routes.SHOPS)
                                Place.HELP_DESK -> nav.navigate(Routes.HELP)
                                Place.TEAMS -> nav.navigate(Routes.NETWORKS)
                                else -> nav.goTab(Routes.CHATS)
                            }
                        },
                        onHelper = { nav.navigate(Routes.helper(it)) },
                        onBoard = { nav.navigate(Routes.board("all")) },
                        onRoadmap = { nav.navigate(Routes.roadmap("all")) },
                        onTeamwork = { nav.navigate(Routes.TEAMWORK) },
                        onNetwork = { nav.navigate(Routes.NETWORKS) },
                        onSettings = { nav.navigate(Routes.SETTINGS) },
                        onAddMachine = { nav.navigate(Routes.ADD_MACHINE) },
                        onCalls = { nav.navigate(Routes.CALLS) },
                        onCall = { machine, id -> nav.navigate(Routes.call(machine, id)) },
                    )
                }
                composable(Routes.CALLS) {
                    CallsScreen(onBack = { nav.popBackStack() }, onCall = { machine, id -> nav.navigate(Routes.call(machine, id)) })
                }
                composable(
                    "call/{machine}/{id}",
                    arguments = listOf(
                        navArgument("machine") { type = NavType.StringType },
                        navArgument("id") { type = NavType.StringType },
                    ),
                ) { entry ->
                    CallScreen(
                        machineId = entry.arguments?.getString("machine").orEmpty(),
                        agentId = entry.arguments?.getString("id").orEmpty(),
                        onHangUp = { nav.popBackStack() },
                        onOpenChat = { id ->
                            nav.popBackStack()
                            nav.navigate(Routes.conversation(id))
                        },
                    )
                }
                composable(Routes.CHATS) {
                    ChatsScreen(
                        onHelp = help,
                        onOpen = { nav.navigate(Routes.conversation(it)) },
                        onFindHelpers = { nav.navigate(Routes.SHOPS) },
                        onNetworks = { nav.navigate(Routes.NETWORKS) },
                        onOpenGroup = { nav.navigate(Routes.group(it)) },
                    )
                }
                composable("group/{id}", arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
                    io.mellowmesh.app.ui.chats.GroupConversationScreen(
                        groupId = entry.arguments?.getString("id").orEmpty(),
                        onBack = { nav.popBackStack() },
                        onTalk = { machine, id ->
                            app.repo.switchMachine(machine)
                            nav.navigate(Routes.conversation(id))
                        },
                    )
                }
                composable(Routes.JOURNEYS) {
                    JourneysScreen(onHelp = help, onOpen = { nav.navigate(Routes.journey(it)) })
                }
                composable("journey/{slug}", arguments = listOf(navArgument("slug") { type = NavType.StringType })) { entry ->
                    JourneyScreen(
                        slug = entry.arguments?.getString("slug").orEmpty(),
                        onBack = { nav.popBackStack() },
                        onTalk = { machine, id ->
                            app.repo.switchMachine(machine)
                            nav.navigate(Routes.conversation(id))
                        },
                        onTodo = { nav.goTab(Routes.TODO) },
                    )
                }
                composable(Routes.NETWORKS) {
                    NetworksScreen(
                        onBack = { nav.popBackStack() },
                        onManage = { machine ->
                            app.repo.switchMachine(machine)
                            nav.navigate(Routes.NETWORK)
                        },
                        onInviteAi = { machine ->
                            app.repo.switchMachine(machine)
                            nav.navigate(Routes.INVITE_AI)
                        },
                        onAddMachine = { nav.navigate(Routes.ADD_MACHINE) },
                        onShops = { nav.navigate(Routes.SHOPS) },
                    )
                }
                composable(Routes.TODO) {
                    TodoScreen(
                        onHelp = help,
                        onBoard = { nav.navigate(Routes.board("all")) },
                        onRoadmap = { nav.navigate(Routes.roadmap("mine")) },
                    )
                }
                composable(Routes.SHOPS) {
                    ShopsScreen(
                        onHelp = help,
                        onChat = { nav.navigate(Routes.conversation(it)) },
                        onHelper = { nav.navigate(Routes.helper(it)) },
                        onMake = { nav.navigate(Routes.NETWORK) },
                        onBack = { nav.popBackStack() },
                    )
                }
                composable(
                    "conversation/{id}",
                    arguments = listOf(navArgument("id") { type = NavType.StringType }),
                ) { entry ->
                    ConversationScreen(
                        conversationId = entry.arguments?.getString("id").orEmpty(),
                        onBack = { nav.popBackStack() },
                        onTeam = { nav.navigate(Routes.team(it)) },
                        onHelper = { nav.navigate(Routes.helper(it)) },
                        onOpenJourney = { nav.navigate(Routes.journey(it)) },
                    )
                }
                composable("helper/{id}", arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
                    val id = entry.arguments?.getString("id").orEmpty()
                    HelperScreen(
                        agentId = id,
                        onBack = { nav.popBackStack() },
                        onChat = { nav.navigate(Routes.conversation(it)) },
                        onBoard = { nav.navigate(Routes.board("agent:$id")) },
                    )
                }
                composable("board/{scope}", arguments = listOf(navArgument("scope") { type = NavType.StringType })) { entry ->
                    val scope = entry.arguments?.getString("scope") ?: "all"
                    BoardScreen(
                        scope = scope,
                        onBack = { nav.popBackStack() },
                        onRoadmap = { nav.navigate(Routes.roadmap(scope)) },
                    )
                }
                composable("roadmap/{scope}", arguments = listOf(navArgument("scope") { type = NavType.StringType })) { entry ->
                    RoadmapScreen(scope = entry.arguments?.getString("scope") ?: "all", onBack = { nav.popBackStack() })
                }
                composable(Routes.TEAMWORK) {
                    TeamworkScreen(onBack = { nav.popBackStack() })
                }
                composable(Routes.NETWORK) {
                    NetworkScreen(
                        onBack = { nav.popBackStack() },
                        onSpace = { nav.navigate(Routes.space(it)) },
                        onTeam = { nav.navigate(Routes.team(it)) },
                        onChat = { nav.navigate(Routes.conversation(it)) },
                        onTeamwork = { nav.navigate(Routes.TEAMWORK) },
                    )
                }
                composable("space/{id}", arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
                    val id = entry.arguments?.getString("id").orEmpty()
                    SpaceEditScreen(spaceId = if (id == Routes.NEW_SPACE) null else id, onBack = { nav.popBackStack() })
                }
                composable("team/{id}", arguments = listOf(navArgument("id") { type = NavType.StringType })) { entry ->
                    val id = entry.arguments?.getString("id").orEmpty()
                    TeamScreen(
                        teamId = id,
                        onBack = { nav.popBackStack() },
                        onChat = { nav.navigate(Routes.conversation(it)) },
                        onBoard = { nav.navigate(Routes.board("team:$id")) },
                    )
                }
                composable(Routes.SETTINGS) {
                    SettingsScreen(
                        onBack = { nav.popBackStack() },
                        onAddMachine = { nav.navigate(Routes.ADD_MACHINE) },
                        onMail = { nav.navigate(Routes.MAIL) },
                        onEmail = { nav.navigate(Routes.EMAIL) },
                        onInviteAi = { nav.navigate(Routes.INVITE_AI) },
                    )
                }
                composable(Routes.INVITE_AI) {
                    io.mellowmesh.app.ui.settings.InviteAiScreen(onBack = { nav.popBackStack() })
                }
                composable(Routes.EMAIL) {
                    io.mellowmesh.app.ui.settings.EmailScreen(onBack = { nav.popBackStack() })
                }
                composable(Routes.MAIL) {
                    io.mellowmesh.app.ui.settings.MailScreen(onBack = { nav.popBackStack() })
                }
                composable(Routes.ADD_MACHINE) {
                    io.mellowmesh.app.ui.welcome.AddMachineScreen(
                        pendingLink = linkToAdd,
                        onLinkConsumed = { linkToAdd = null },
                        onDone = { nav.popBackStack() },
                    )
                }
                composable(Routes.HELP) {
                    HelpScreen(onBack = { nav.popBackStack() })
                }
            }

            if (!connected && home != null) {
                Text(
                    stringResource(R.string.offline_banner),
                    style = MaterialTheme.typography.labelMedium,
                    color = Mesh.Ink2,
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .statusBarsPadding()
                        .background(Mesh.AmberTint)
                        .padding(horizontal = 12.dp, vertical = 4.dp),
                )
            }

            NoticeOverlay(
                notice = notice,
                onOpen = { n ->
                    notice = null
                    val id = n.interruption.conversationId
                    if (n.interruption.decisionId != null) nav.goTab(Routes.TODO)
                    else if (id != null) nav.navigate(Routes.conversation(id))
                },
                onLater = {
                    notice = null
                    app.interruptions.snooze()
                },
                onDismiss = { notice = null },
            )
        }
    }
}

/** Whisper: a quiet strip at the top. Tap: the helper peeks from the edge with Now / Later. */
@Composable
private fun NoticeOverlay(
    notice: InAppNotice?,
    onOpen: (InAppNotice) -> Unit,
    onLater: () -> Unit,
    onDismiss: () -> Unit,
) {
    Box(Modifier.fillMaxSize()) {
        AnimatedVisibility(
            visible = notice?.level == Level.WHISPER,
            enter = slideInVertically { -it } + fadeIn(),
            exit = slideOutVertically { -it } + fadeOut(),
            modifier = Modifier.align(Alignment.TopCenter),
        ) {
            val n = notice
            if (n != null) {
                MeshCard(
                    modifier = Modifier
                        .statusBarsPadding()
                        .padding(horizontal = 16.dp, vertical = 8.dp)
                        .fillMaxWidth(),
                    contentPadding = 12.dp,
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        HelperBlob(Mesh.Indigo, Mood.DONE, 32.dp)
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(n.interruption.title, style = MaterialTheme.typography.titleSmall, color = Mesh.Ink)
                            if (n.interruption.body.isNotBlank()) {
                                Text(n.interruption.body, style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2, maxLines = 2)
                            }
                        }
                        TextButton(onClick = { onOpen(n) }) { Text(stringResource(R.string.open), color = Mesh.Indigo) }
                    }
                }
            }
        }
        AnimatedVisibility(
            visible = notice?.level == Level.TAP,
            enter = slideInHorizontally { it } + fadeIn(),
            exit = slideOutHorizontally { it } + fadeOut(),
            modifier = Modifier.align(Alignment.BottomEnd),
        ) {
            val n = notice
            if (n != null) {
                MeshCard(
                    modifier = Modifier.padding(16.dp).width(300.dp),
                    color = Mesh.AmberTint,
                    contentPadding = 12.dp,
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        HelperBlob(Mesh.Amber, Mood.WAITING, 44.dp)
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(n.interruption.title, style = MaterialTheme.typography.titleSmall, color = Mesh.Ink)
                            Text(n.interruption.body, style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2, maxLines = 2)
                        }
                    }
                    Row {
                        TextButton(onClick = { onOpen(n) }) { Text(stringResource(R.string.now), color = Mesh.Ink) }
                        TextButton(onClick = onLater) { Text(stringResource(R.string.later), color = Mesh.Ink2) }
                        Spacer(Modifier.weight(1f))
                        TextButton(onClick = onDismiss) { Text(stringResource(R.string.close), color = Mesh.Ink3) }
                    }
                }
            }
        }
    }
}
