use std::collections::VecDeque;

use markdawn_style::DiagramCurve;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphDir {
    #[default]
    Tb,
    Bt,
    Lr,
    Rl,
}

#[derive(Debug, Clone)]
pub struct GraphNodeInput {
    pub width: f32,
    pub height: f32,
    pub cluster: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct GraphClusterInput {
    pub parent: Option<usize>,
    pub title_w: f32,
    pub title_h: f32,
    pub padding: f32,
}

#[derive(Debug, Clone)]
pub struct GraphEdgeInput {
    pub from: usize,
    pub to: usize,
    pub min_len: usize,
    pub label_w: f32,
    pub label_h: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct NodePos {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct ClusterPos {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone)]
pub struct EdgeRoute {
    pub points: Vec<(f32, f32)>,
    pub label_center: Option<(f32, f32)>,
    pub start_angle_rad: f32,
    pub end_angle_rad: f32,
}

#[derive(Debug, Clone)]
pub struct GraphLayout {
    pub width: f32,
    pub height: f32,
    pub nodes: Vec<NodePos>,
    pub clusters: Vec<ClusterPos>,
    pub edges: Vec<EdgeRoute>,
}

pub fn layout_layered_graph(
    dir: GraphDir,
    nodes_in: &[GraphNodeInput],
    clusters_in: &[GraphClusterInput],
    edges_in: &[GraphEdgeInput],
    node_spacing: f32,
    rank_spacing: f32,
    curve: DiagramCurve,
) -> GraphLayout {
    let n = nodes_in.len();
    if n == 0 {
        return GraphLayout {
            width: 80.0,
            height: 40.0,
            nodes: Vec::new(),
            clusters: vec![
                ClusterPos {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                };
                clusters_in.len()
            ],
            edges: Vec::new(),
        };
    }

    let horizontal = matches!(dir, GraphDir::Lr | GraphDir::Rl);
    let reversed_axis = matches!(dir, GraphDir::Bt | GraphDir::Rl);

    // Canonical orientation: rank grows along Y (rank_dim), cross grows along X (cross_dim).
    let node_cross = |i: usize| -> f32 {
        if horizontal {
            nodes_in[i].height
        } else {
            nodes_in[i].width
        }
    };
    let node_rank_dim = |i: usize| -> f32 {
        if horizontal {
            nodes_in[i].width
        } else {
            nodes_in[i].height
        }
    };

    // 1. Cycle breaking via DFS (reversing back edges for DAG layout)
    let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut self_loops: Vec<usize> = Vec::new();
    for (ei, e) in edges_in.iter().enumerate() {
        if e.from == e.to {
            self_loops.push(ei);
        } else if e.from < n && e.to < n {
            adj[e.from].push((e.to, ei));
        }
    }

    let mut state = vec![0u8; n]; // 0=unvisited, 1=active, 2=done
    let mut edge_reversed = vec![false; edges_in.len()];
    fn dfs_cycle(
        u: usize,
        adj: &[Vec<(usize, usize)>],
        state: &mut [u8],
        edge_reversed: &mut [bool],
    ) {
        state[u] = 1;
        for &(v, ei) in &adj[u] {
            if state[v] == 1 {
                edge_reversed[ei] = true;
            } else if state[v] == 0 {
                dfs_cycle(v, adj, state, edge_reversed);
            }
        }
        state[u] = 2;
    }
    for i in 0..n {
        if state[i] == 0 {
            dfs_cycle(i, &adj, &mut state, &mut edge_reversed);
        }
    }

    // Build oriented DAG edges
    let mut dag_out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for (ei, e) in edges_in.iter().enumerate() {
        if e.from == e.to || e.from >= n || e.to >= n {
            continue;
        }
        let (u, v) = if edge_reversed[ei] {
            (e.to, e.from)
        } else {
            (e.from, e.to)
        };
        dag_out[u].push((v, ei));
        indeg[v] += 1;
    }

    // 2. Topological longest-path rank assignment + sink tightening
    let mut topo = Vec::with_capacity(n);
    let mut in_topo = vec![false; n];
    let mut q: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut indeg_tmp = indeg.clone();
    while let Some(u) = q.pop_front() {
        topo.push(u);
        in_topo[u] = true;
        for &(v, _) in &dag_out[u] {
            indeg_tmp[v] -= 1;
            if indeg_tmp[v] == 0 {
                q.push_back(v);
            }
        }
    }
    for (i, &seen) in in_topo.iter().enumerate() {
        if !seen {
            topo.push(i);
        }
    }

    let mut rank = vec![0usize; n];
    for &u in &topo {
        for &(v, ei) in &dag_out[u] {
            let min_span = edges_in[ei].min_len.max(1);
            if rank[v] < rank[u] + min_span {
                rank[v] = rank[u] + min_span;
            }
        }
    }
    // Tighten sources closer to their children where possible
    for &u in topo.iter().rev() {
        if !dag_out[u].is_empty() {
            let min_child = dag_out[u]
                .iter()
                .map(|&(v, ei)| rank[v].saturating_sub(edges_in[ei].min_len.max(1)))
                .min()
                .unwrap_or(rank[u]);
            if min_child > rank[u] {
                rank[u] = min_child;
            }
        }
    }

    let max_rank = rank.iter().copied().max().unwrap_or(0);

    // 3. Expand multi-rank edges into virtual dummy nodes
    #[derive(Clone)]
    struct VNode {
        rank: usize,
        cross_size: f32,
        rank_size: f32,
        cluster: Option<usize>,
    }

    let mut vnodes: Vec<VNode> = (0..n)
        .map(|i| VNode {
            rank: rank[i],
            cross_size: node_cross(i),
            rank_size: node_rank_dim(i),
            cluster: nodes_in[i].cluster,
        })
        .collect();

    let mut edge_chain: Vec<Vec<usize>> = vec![Vec::new(); edges_in.len()];
    for (ei, e) in edges_in.iter().enumerate() {
        if e.from == e.to || e.from >= n || e.to >= n {
            continue;
        }
        let (u, v) = if edge_reversed[ei] {
            (e.to, e.from)
        } else {
            (e.from, e.to)
        };
        let r0 = rank[u];
        let r1 = rank[v];
        let mut chain = vec![u];
        let mid_rank = r0 + (r1 - r0) / 2;
        for r in (r0 + 1)..r1 {
            let is_label_rank = r == mid_rank && e.label_w > 0.0;
            let cw = if is_label_rank {
                if horizontal { e.label_h + 12.0 } else { e.label_w + 16.0 }
            } else {
                10.0
            };
            let rh = if is_label_rank {
                if horizontal { e.label_w + 12.0 } else { e.label_h + 8.0 }
            } else {
                4.0
            };
            let vid = vnodes.len();
            vnodes.push(VNode {
                rank: r,
                cross_size: cw,
                rank_size: rh,
                cluster: None,
            });
            chain.push(vid);
        }
        chain.push(v);
        edge_chain[ei] = chain;
    }

    // Build virtual adjacency per layer
    let total_v = vnodes.len();
    let mut v_up: Vec<Vec<usize>> = vec![Vec::new(); total_v];
    let mut v_down: Vec<Vec<usize>> = vec![Vec::new(); total_v];
    for chain in &edge_chain {
        for w in chain.windows(2) {
            v_down[w[0]].push(w[1]);
            v_up[w[1]].push(w[0]);
        }
    }

    // Group into layers ordered initially by cluster & index
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_rank + 1];
    for (vi, vn) in vnodes.iter().enumerate() {
        layers[vn.rank].push(vi);
    }
    for layer in &mut layers {
        layer.sort_by_key(|&vi| (vnodes[vi].cluster.unwrap_or(usize::MAX), vi));
    }

    // 4. Barycenter crossing minimization (8 sweeps)
    let mut order_in_layer = vec![0usize; total_v];
    let update_order = |layers: &[Vec<usize>], ord: &mut [usize]| {
        for layer in layers {
            for (pos, &vi) in layer.iter().enumerate() {
                ord[vi] = pos;
            }
        }
    };
    update_order(&layers, &mut order_in_layer);

    for sweep in 0usize..8 {
        if sweep.is_multiple_of(2) {
            for r in 1..layers.len() {
                let mut keyed: Vec<(f32, usize, usize)> = layers[r]
                    .iter()
                    .enumerate()
                    .map(|(cur_pos, &vi)| {
                        let ups = &v_up[vi];
                        let bary = if ups.is_empty() {
                            cur_pos as f32
                        } else {
                            ups.iter().map(|&u| order_in_layer[u] as f32).sum::<f32>()
                                / ups.len() as f32
                        };
                        (bary, cur_pos, vi)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                layers[r] = keyed.into_iter().map(|k| k.2).collect();
                update_order(&layers, &mut order_in_layer);
            }
        } else {
            for r in (0..layers.len().saturating_sub(1)).rev() {
                let mut keyed: Vec<(f32, usize, usize)> = layers[r]
                    .iter()
                    .enumerate()
                    .map(|(cur_pos, &vi)| {
                        let downs = &v_down[vi];
                        let bary = if downs.is_empty() {
                            cur_pos as f32
                        } else {
                            downs.iter().map(|&d| order_in_layer[d] as f32).sum::<f32>()
                                / downs.len() as f32
                        };
                        (bary, cur_pos, vi)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                layers[r] = keyed.into_iter().map(|k| k.2).collect();
                update_order(&layers, &mut order_in_layer);
            }
        }
    }

    // Group cluster members contiguously on each layer if clusters exist
    if !clusters_in.is_empty() {
        for layer in &mut layers {
            layer.sort_by_key(|&vi| {
                let root = cluster_root(vnodes[vi].cluster, clusters_in);
                (root.unwrap_or(usize::MAX), order_in_layer[vi])
            });
            for (pos, &vi) in layer.iter().enumerate() {
                order_in_layer[vi] = pos;
            }
        }
    }

    // 5. Coordinate assignment (cross axis & rank axis)
    let mut cross_center = vec![0.0f32; total_v];
    for layer in &layers {
        let mut cursor = 0.0f32;
        let mut prev_cluster: Option<usize> = None;
        for (idx, &vi) in layer.iter().enumerate() {
            let cw = vnodes[vi].cross_size;
            let cl = vnodes[vi].cluster;
            if idx > 0 {
                let extra = if cl != prev_cluster && (cl.is_some() || prev_cluster.is_some()) {
                    20.0
                } else {
                    0.0
                };
                cursor += node_spacing + extra;
            }
            cross_center[vi] = cursor + cw * 0.5;
            cursor += cw;
            prev_cluster = cl;
        }
    }

    // Pull centers smoothly toward connected neighbors while keeping ordering + min spacing
    for pass in 0usize..6 {
        let iter_layers: Vec<usize> = if pass.is_multiple_of(2) {
            (0..layers.len()).collect()
        } else {
            (0..layers.len()).rev().collect()
        };
        for r in iter_layers {
            let layer = &layers[r];
            if layer.is_empty() {
                continue;
            }
            let mut desired = vec![0.0f32; layer.len()];
            for (i, &vi) in layer.iter().enumerate() {
                let mut sum = 0.0f32;
                let mut cnt = 0usize;
                for &u in &v_up[vi] {
                    sum += cross_center[u];
                    cnt += 1;
                }
                for &d in &v_down[vi] {
                    sum += cross_center[d];
                    cnt += 1;
                }
                desired[i] = if cnt > 0 {
                    sum / cnt as f32
                } else {
                    cross_center[vi]
                };
            }

            // Left-to-right constraint projection
            for i in 0..layer.len() {
                let vi = layer[i];
                let mut x = desired[i];
                if i > 0 {
                    let prev_v = layer[i - 1];
                    let extra = if vnodes[vi].cluster != vnodes[prev_v].cluster
                        && (vnodes[vi].cluster.is_some() || vnodes[prev_v].cluster.is_some())
                    {
                        20.0
                    } else {
                        0.0
                    };
                    let min_x = cross_center[prev_v]
                        + vnodes[prev_v].cross_size * 0.5
                        + node_spacing
                        + extra
                        + vnodes[vi].cross_size * 0.5;
                    if x < min_x {
                        x = min_x;
                    }
                }
                cross_center[vi] = x;
            }
            // Right-to-left compaction to center nicely
            for i in (0..layer.len().saturating_sub(1)).rev() {
                let vi = layer[i];
                let next_v = layer[i + 1];
                let extra = if vnodes[vi].cluster != vnodes[next_v].cluster
                    && (vnodes[vi].cluster.is_some() || vnodes[next_v].cluster.is_some())
                {
                    20.0
                } else {
                    0.0
                };
                let max_x = cross_center[next_v]
                    - vnodes[next_v].cross_size * 0.5
                    - node_spacing
                    - extra
                    - vnodes[vi].cross_size * 0.5;
                if cross_center[vi] > max_x {
                    cross_center[vi] = max_x;
                }
            }
        }
    }

    // Center each layer symmetrically around the global max layer width if disconnected
    let min_cross = vnodes
        .iter()
        .enumerate()
        .map(|(i, vn)| cross_center[i] - vn.cross_size * 0.5)
        .fold(f32::MAX, f32::min);
    for c in &mut cross_center {
        *c -= min_cross;
    }

    // Rank coordinates (expanding rank gaps if labeled edges span between adjacent ranks)
    let mut layer_depth = vec![0.0f32; layers.len()];
    for (r, layer) in layers.iter().enumerate() {
        layer_depth[r] = layer
            .iter()
            .map(|&vi| vnodes[vi].rank_size)
            .fold(20.0f32, f32::max);
    }

    let mut extra_rank_gap = vec![0.0f32; layers.len()];
    for e in edges_in {
        if e.from == e.to || e.from >= n || e.to >= n || e.label_w <= 0.0 {
            continue;
        }
        let r0 = rank[e.from].min(rank[e.to]);
        let r1 = rank[e.from].max(rank[e.to]);
        if r1 == r0 + 1 {
            let need = if horizontal { e.label_w + 20.0 } else { e.label_h + 16.0 };
            if extra_rank_gap[r0] < need {
                extra_rank_gap[r0] = need;
            }
        }
    }
    // Also reserve vertical room for cluster titles between ranks
    for (ci, cl) in clusters_in.iter().enumerate() {
        let min_r = (0..n)
            .filter(|&i| in_cluster_tree(nodes_in[i].cluster, ci, clusters_in))
            .map(|i| rank[i])
            .min();
        if let Some(mr) = min_r
            && mr > 0
            && extra_rank_gap[mr - 1] < cl.title_h + cl.padding
        {
            extra_rank_gap[mr - 1] = cl.title_h + cl.padding;
        }
    }

    let mut rank_center = vec![0.0f32; layers.len()];
    let mut r_cursor = 0.0f32;
    for r in 0..layers.len() {
        if r > 0 {
            r_cursor += rank_spacing.max(extra_rank_gap[r - 1]);
        }
        rank_center[r] = r_cursor + layer_depth[r] * 0.5;
        r_cursor += layer_depth[r];
    }

    // Map canonical `(cross, rank)` -> actual `(x, y)` coordinates
    let total_canon_cross = vnodes
        .iter()
        .enumerate()
        .map(|(i, vn)| cross_center[i] + vn.cross_size * 0.5)
        .fold(0.0f32, f32::max);
    let total_canon_rank = r_cursor;

    let map_point = |canon_cross: f32, canon_rank: f32| -> (f32, f32) {
        let cr = if reversed_axis {
            total_canon_rank - canon_rank
        } else {
            canon_rank
        };
        if horizontal {
            (cr, canon_cross)
        } else {
            (canon_cross, cr)
        }
    };

    let mut node_pos = Vec::with_capacity(n);
    for i in 0..n {
        let (cx, cy) = map_point(cross_center[i], rank_center[rank[i]]);
        let w = nodes_in[i].width;
        let h = nodes_in[i].height;
        node_pos.push(NodePos {
            x: cx - w * 0.5,
            y: cy - h * 0.5,
            w,
            h,
        });
    }

    // 6. Compute cluster bounding boxes bottom-up (so nested clusters wrap inner clusters)
    let mut clusters_pos = vec![
        ClusterPos {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0
        };
        clusters_in.len()
    ];
    let mut cluster_has_content = vec![false; clusters_in.len()];
    for ci in (0..clusters_in.len()).rev() {
        let mut x0 = f32::MAX;
        let mut y0 = f32::MAX;
        let mut x1 = f32::MIN;
        let mut y1 = f32::MIN;
        let mut any = false;
        for (ni, nd) in nodes_in.iter().enumerate() {
            if nd.cluster == Some(ci) {
                let p = node_pos[ni];
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x + p.w);
                y1 = y1.max(p.y + p.h);
                any = true;
            }
        }
        for (sub_ci, sub_in) in clusters_in.iter().enumerate() {
            if sub_in.parent == Some(ci) && cluster_has_content[sub_ci] {
                let sp = clusters_pos[sub_ci];
                x0 = x0.min(sp.x);
                y0 = y0.min(sp.y);
                x1 = x1.max(sp.x + sp.w);
                y1 = y1.max(sp.y + sp.h);
                any = true;
            }
        }
        if any {
            let pad = clusters_in[ci].padding;
            let th = clusters_in[ci].title_h;
            let min_w = (clusters_in[ci].title_w + pad * 2.0).max(x1 - x0 + pad * 2.0);
            let cx = (x0 + x1) * 0.5;
            clusters_pos[ci] = ClusterPos {
                x: cx - min_w * 0.5,
                y: y0 - pad - th,
                w: min_w,
                h: (y1 - y0) + pad * 2.0 + th,
            };
            cluster_has_content[ci] = true;
        }
    }

    // Shift everything so top-left starts at (0, 0) cleanly even with cluster headers
    let mut min_x = node_pos.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let mut min_y = node_pos.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    for (ci, cp) in clusters_pos.iter().enumerate() {
        if cluster_has_content[ci] {
            min_x = min_x.min(cp.x);
            min_y = min_y.min(cp.y);
        }
    }
    if min_x.is_finite() && min_y.is_finite() {
        for p in &mut node_pos {
            p.x -= min_x;
            p.y -= min_y;
        }
        for (ci, cp) in clusters_pos.iter_mut().enumerate() {
            if cluster_has_content[ci] {
                cp.x -= min_x;
                cp.y -= min_y;
            }
        }
    }

    // 7. Route edges with distributed attachment ports & smooth/orthogonal/straight waypoints
    let mut out_port_counts = vec![0usize; n];
    let mut in_port_counts = vec![0usize; n];
    for e in edges_in {
        if e.from != e.to && e.from < n && e.to < n {
            out_port_counts[e.from] += 1;
            in_port_counts[e.to] += 1;
        }
    }
    let mut out_port_seen = vec![0usize; n];
    let mut in_port_seen = vec![0usize; n];

    let mut edges_out = Vec::with_capacity(edges_in.len());
    let mut max_loop_extra_x = 0.0f32;

    for (ei, e) in edges_in.iter().enumerate() {
        if e.from >= n || e.to >= n {
            edges_out.push(EdgeRoute {
                points: Vec::new(),
                label_center: None,
                start_angle_rad: 0.0,
                end_angle_rad: 0.0,
            });
            continue;
        }
        if e.from == e.to {
            // Self-loop on right side of node
            let np = node_pos[e.from];
            let loop_w = 34.0 + e.label_w * 0.5;
            let y1 = np.y + np.h * 0.30;
            let y2 = np.y + np.h * 0.70;
            let rx = np.x + np.w;
            let pts = vec![
                (rx, y1),
                (rx + 28.0, y1 - 12.0),
                (rx + 28.0, y2 + 12.0),
                (rx, y2),
            ];
            max_loop_extra_x = max_loop_extra_x.max(rx + loop_w + 16.0);
            edges_out.push(EdgeRoute {
                points: pts,
                label_center: Some((rx + 32.0 + e.label_w * 0.4, (y1 + y2) * 0.5)),
                start_angle_rad: 0.0,
                end_angle_rad: std::f32::consts::PI,
            });
            continue;
        }

        let chain = &edge_chain[ei];
        let rev = edge_reversed[ei];
        let mut pts: Vec<(f32, f32)> = Vec::new();

        let src_idx = out_port_seen[e.from];
        out_port_seen[e.from] += 1;
        let src_tot = out_port_counts[e.from].max(1);
        let dst_idx = in_port_seen[e.to];
        in_port_seen[e.to] += 1;
        let dst_tot = in_port_counts[e.to].max(1);

        let src_off = ((src_idx as f32 + 0.5) / src_tot as f32) - 0.5;
        let dst_off = ((dst_idx as f32 + 0.5) / dst_tot as f32) - 0.5;

        let sp = node_pos[e.from];
        let dp = node_pos[e.to];

        let start_pt = if horizontal {
            let going_right = dp.x + dp.w * 0.5 >= sp.x + sp.w * 0.5;
            (
                if going_right { sp.x + sp.w } else { sp.x },
                sp.y + sp.h * (0.5 + src_off * 0.55),
            )
        } else {
            let going_down = dp.y + dp.h * 0.5 >= sp.y + sp.h * 0.5;
            (
                sp.x + sp.w * (0.5 + src_off * 0.55),
                if going_down { sp.y + sp.h } else { sp.y },
            )
        };

        let end_pt = if horizontal {
            let going_right = dp.x + dp.w * 0.5 >= sp.x + sp.w * 0.5;
            (
                if going_right { dp.x } else { dp.x + dp.w },
                dp.y + dp.h * (0.5 + dst_off * 0.55),
            )
        } else {
            let going_down = dp.y + dp.h * 0.5 >= sp.y + sp.h * 0.5;
            (
                dp.x + dp.w * (0.5 + dst_off * 0.55),
                if going_down { dp.y } else { dp.y + dp.h },
            )
        };

        pts.push(start_pt);
        if chain.len() > 2 {
            let dummy_slice = &chain[1..chain.len() - 1];
            let iter: Box<dyn Iterator<Item = &usize>> = if rev {
                Box::new(dummy_slice.iter().rev())
            } else {
                Box::new(dummy_slice.iter())
            };
            for &vid in iter {
                let (mut vx, mut vy) = map_point(cross_center[vid], rank_center[vnodes[vid].rank]);
                if min_x.is_finite() {
                    vx -= min_x;
                    vy -= min_y;
                }
                pts.push((vx, vy));
            }
        } else if curve == DiagramCurve::Orthogonal
            && ((horizontal && (start_pt.1 - end_pt.1).abs() > 2.0)
                || (!horizontal && (start_pt.0 - end_pt.0).abs() > 2.0))
        {
            if horizontal {
                let mid_x = (start_pt.0 + end_pt.0) * 0.5;
                pts.push((mid_x, start_pt.1));
                pts.push((mid_x, end_pt.1));
            } else {
                let mid_y = (start_pt.1 + end_pt.1) * 0.5;
                pts.push((start_pt.0, mid_y));
                pts.push((end_pt.0, mid_y));
            }
        } else if curve == DiagramCurve::Smooth && rev {
            // Back-edges curve outward gently so they don't cut straight over nodes
            let mid_x = (start_pt.0 + end_pt.0) * 0.5 + if horizontal { 0.0 } else { 26.0 };
            let mid_y = (start_pt.1 + end_pt.1) * 0.5 + if horizontal { 26.0 } else { 0.0 };
            pts.push((mid_x, mid_y));
        }
        pts.push(end_pt);

        let label_center = if e.label_w > 0.0 {
            Some(polyline_midpoint(&pts))
        } else {
            None
        };
        let p0 = pts[0];
        let p1 = pts[1];
        let pn1 = pts[pts.len() - 2];
        let pn = pts[pts.len() - 1];
        let start_angle_rad = (p0.1 - p1.1).atan2(p0.0 - p1.0);
        let end_angle_rad = (pn.1 - pn1.1).atan2(pn.0 - pn1.0);

        edges_out.push(EdgeRoute {
            points: pts,
            label_center,
            start_angle_rad,
            end_angle_rad,
        });
    }

    let mut total_w = node_pos
        .iter()
        .map(|p| p.x + p.w)
        .fold(0.0f32, f32::max)
        .max(max_loop_extra_x);
    let mut total_h = node_pos.iter().map(|p| p.y + p.h).fold(0.0f32, f32::max);
    for (ci, cp) in clusters_pos.iter().enumerate() {
        if cluster_has_content[ci] {
            total_w = total_w.max(cp.x + cp.w);
            total_h = total_h.max(cp.y + cp.h);
        }
    }
    for er in &edges_out {
        for &(px, py) in &er.points {
            total_w = total_w.max(px + 8.0);
            total_h = total_h.max(py + 8.0);
        }
        if let Some((lx, ly)) = er.label_center {
            total_w = total_w.max(lx + 36.0);
            total_h = total_h.max(ly + 14.0);
        }
    }

    let _ = total_canon_cross;
    GraphLayout {
        width: total_w.max(60.0),
        height: total_h.max(40.0),
        nodes: node_pos,
        clusters: clusters_pos,
        edges: edges_out,
    }
}

fn cluster_root(mut c: Option<usize>, clusters: &[GraphClusterInput]) -> Option<usize> {
    let mut guard = 0usize;
    while let Some(ci) = c {
        if guard > clusters.len() {
            break;
        }
        guard += 1;
        if let Some(p) = clusters.get(ci).and_then(|cl| cl.parent) {
            c = Some(p);
        } else {
            return Some(ci);
        }
    }
    None
}

fn in_cluster_tree(mut c: Option<usize>, target: usize, clusters: &[GraphClusterInput]) -> bool {
    let mut guard = 0usize;
    while let Some(ci) = c {
        if ci == target {
            return true;
        }
        if guard > clusters.len() {
            break;
        }
        guard += 1;
        c = clusters.get(ci).and_then(|cl| cl.parent);
    }
    false
}

fn polyline_midpoint(pts: &[(f32, f32)]) -> (f32, f32) {
    if pts.is_empty() {
        return (0.0, 0.0);
    }
    if pts.len() == 1 {
        return pts[0];
    }
    let mut lens = Vec::with_capacity(pts.len() - 1);
    let mut total = 0.0f32;
    for w in pts.windows(2) {
        let l = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        lens.push(l);
        total += l;
    }
    let half = total * 0.5;
    let mut acc = 0.0f32;
    for (i, &l) in lens.iter().enumerate() {
        if acc + l >= half && l > 1e-4 {
            let f = (half - acc) / l;
            return (
                pts[i].0 + (pts[i + 1].0 - pts[i].0) * f,
                pts[i].1 + (pts[i + 1].1 - pts[i].1) * f,
            );
        }
        acc += l;
    }
    pts[pts.len() / 2]
}
