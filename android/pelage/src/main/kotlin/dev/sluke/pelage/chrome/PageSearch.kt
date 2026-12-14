@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)

package dev.sluke.pelage.chrome

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.ExpandedDockedSearchBar
import androidx.compose.material3.ExpandedFullScreenSearchBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SearchBar
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.SearchBarState
import androidx.compose.material3.SearchBarValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSearchBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.sluke.pelage.bridge.Prop
import dev.sluke.pelage.controls.Symbols
import dev.sluke.pelage.host.ControlHost
import dev.sluke.pelage.host.ControlNode
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** The collapsed search bar's width beside the title on a wide window. */
private val DOCKED_WIDTH = 312.dp

/** The page's one search: the bar in the top app bar and the view it expands into share it. */
internal class PageSearchState(val bar: SearchBarState, val text: TextFieldState)

private val LocalPageSearch = staticCompositionLocalOf<PageSearchState?> { null }

/** Gives the top app bar and the search view one search state for the window. */
@Composable
internal fun ProvidePageSearch(content: @Composable () -> Unit) {
    val state = PageSearchState(rememberSearchBarState(), rememberTextFieldState())
    CompositionLocalProvider(LocalPageSearch provides state, content = content)
}

/** The edits a person makes reach the app, each a turn later in Rust. */
@Composable
private fun ReportQuery(host: ControlHost, node: ControlNode, text: TextFieldState) {
    LaunchedEffect(node, text) {
        snapshotFlow { text.text.toString() }.drop(1).collect {
            host.sendText(node, it, ChromeChannel.QUERY)
        }
    }
}

@Composable
private fun InputField(host: ControlHost, node: ControlNode, search: PageSearchState) {
    val scope = rememberCoroutineScope()
    val clear = Symbols.vector("close")
    SearchBarDefaults.InputField(
        textFieldState = search.text,
        searchBarState = search.bar,
        onSearch = { host.sendSubmit(node, it, ChromeChannel.SUBMIT) },
        placeholder = { Text(node.string(Prop.PLACEHOLDER).orEmpty(), maxLines = 1) },
        leadingIcon = {
            val back = Symbols.vector("arrow_back")
            val find = Symbols.vector("search")
            if (search.bar.currentValue == SearchBarValue.Expanded && back != null) {
                IconButton(onClick = { scope.launch { search.bar.animateToCollapsed() } }) {
                    Icon(back, contentDescription = "Back")
                }
            } else if (find != null) {
                Icon(find, contentDescription = null)
            }
        },
        trailingIcon = {
            if (search.text.text.isNotEmpty() && clear != null) {
                IconButton(onClick = { search.text.setTextAndPlaceCursorAtEnd("") }) {
                    Icon(clear, contentDescription = "Clear")
                }
            }
        },
    )
}

/**
 * The search in the top app bar: a search icon on a phone-sized window, which opens the search
 * view full screen, and from 600 dp a search bar beside the title that docks its results under
 * it.
 */
@Composable
internal fun RowScope.SearchAction(host: ControlHost, node: ControlNode, wide: Boolean) {
    val search = LocalPageSearch.current ?: return
    val scope = rememberCoroutineScope()
    if (wide) {
        SearchBar(
            state = search.bar,
            inputField = { InputField(host, node, search) },
            modifier = Modifier.width(DOCKED_WIDTH),
        )
        return
    }
    val icon = Symbols.vector("search") ?: return
    IconButton(onClick = { scope.launch { search.bar.animateToExpanded() } }) {
        Icon(icon, contentDescription = "Search")
    }
}

/**
 * The search view the bar expands into: results grouped under their headings while there is a
 * query, recent searches while there is none. Full screen under 600 dp, docked from there.
 */
@Composable
internal fun PageSearchView(host: ControlHost, wide: Boolean) {
    val node = host.pageChrome ?: return
    if (node.string(Prop.PLACEHOLDER) == null) return
    val search = LocalPageSearch.current ?: return
    ReportQuery(host, node, search.text)
    val scope = rememberCoroutineScope()
    val pick: (String) -> Unit = { id ->
        host.sendText(node, id, ChromeChannel.PICK)
        scope.launch { search.bar.animateToCollapsed() }
    }
    val results: @Composable () -> Unit = { SearchResults(host, node, search, pick) }
    if (wide) {
        ExpandedDockedSearchBar(state = search.bar, inputField = { InputField(host, node, search) }) {
            results()
        }
    } else {
        ExpandedFullScreenSearchBar(state = search.bar, inputField = { InputField(host, node, search) }) {
            results()
        }
    }
}

@Composable
private fun SearchResults(host: ControlHost, node: ControlNode, search: PageSearchState, pick: (String) -> Unit) {
    @Suppress("UNCHECKED_CAST")
    val fields = node.props[Prop.RESULTS] as? List<String> ?: emptyList()
    @Suppress("UNCHECKED_CAST")
    val suggestions = node.props[Prop.SUGGESTIONS] as? List<String> ?: emptyList()
    val groups = remember(fields) { ChromeModel.results(fields) }
    val history = Symbols.vector("history")
    LazyColumn {
        if (search.text.text.isEmpty()) {
            items(suggestions) { suggestion ->
                ListItem(
                    leadingContent = history?.let { { Icon(it, contentDescription = null) } },
                    modifier = Modifier.clickable {
                        search.text.setTextAndPlaceCursorAtEnd(suggestion)
                        host.sendText(node, suggestion, ChromeChannel.QUERY)
                    },
                ) {
                    Text(suggestion, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            return@LazyColumn
        }
        for (group in groups) {
            if (group.title.isNotEmpty()) {
                item(key = "group:${group.title}") {
                    Text(
                        group.title,
                        style = MaterialTheme.typography.titleSmall,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier
                            .semantics { heading() }
                            .padding(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 8.dp),
                    )
                }
            }
            items(group.rows, key = { "row:${it.id}" }) { row ->
                val icon = Symbols.vector(row.symbol)
                ListItem(
                    supportingContent = row.detail.takeIf { it.isNotEmpty() }?.let {
                        { Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    },
                    leadingContent = icon?.let { { Icon(it, contentDescription = null) } },
                    modifier = Modifier.clickable { pick(row.id) },
                ) {
                    Text(row.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}
