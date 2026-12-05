//! VRM spring bones (`VRMC_springBone` for 1.0 and `secondaryAnimation` for 0.x):
//! load-time validation and precomputation of topological order, followed by
//! single-pass O(N) Verlet simulation with cached collider matrices.

use std::collections::HashSet;

use serde_json::Value;

use crate::{
    glb::Glb,
    math3::{Mat4, Quat, V3},
    vrm::{NodePose, NodeRest, vector},
};

/// A collider a spring bone runs into (`VRMC_springBone`'s colliders, or 0.x's collider groups).
#[derive(Debug, Clone)]
pub struct Collider {
    /// The node it stands on (guaranteed `< nodes.len()`).
    pub node: usize,
    pub shape: Shape,
}

/// The shape of a collider; its own offset goes into the world matrix.
#[derive(Debug, Clone)]
pub enum Shape {
    Sphere { offset: V3, radius: f64 },
    Capsule { offset: V3, tail: V3, radius: f64 },
    Plane { offset: V3, normal: V3 },
}

impl Shape {
    /// How far `point` is outside the shape (negative inside it), and the push-out normal.
    pub(crate) fn collide(&self, matrix: &Mat4, point: V3, radius: f64) -> (f64, V3) {
        match self {
            Shape::Sphere { radius: r, .. } => {
                let mut out = point - matrix.position();
                let length = out.length();
                let distance = length - radius - r;
                if distance < 0.0 {
                    out = if length > 1e-12 { out.scale(1.0 / length) } else { V3::Y };
                }
                (distance, out)
            }
            Shape::Capsule { offset, tail, radius: r } => {
                let at = matrix.position();
                let axis = (*tail - *offset).through(matrix) - at;
                let length_sq = axis.dot(axis);
                let mut out = point - at;
                let dot = axis.dot(out);
                if dot > 0.0 {
                    out = if length_sq <= dot { out - axis } else { out - axis.scale(dot / length_sq) };
                }
                let length = out.length();
                let distance = length - radius - r;
                if distance < 0.0 {
                    out = if length > 1e-12 { out.scale(1.0 / length) } else { V3::Y };
                }
                (distance, out)
            }
            Shape::Plane { normal, .. } => {
                let nm = matrix.normal_matrix();
                let n = normal.through_normal(&nm).normalized();
                ((point - matrix.position()).dot(n) - radius, n)
            }
        }
    }

    fn offset(&self) -> V3 {
        match self {
            Shape::Sphere { offset, .. } | Shape::Capsule { offset, .. } | Shape::Plane { offset, .. } => *offset,
        }
    }
}

/// One joint of a spring bone: the bone it turns, the bone its tail hangs on, and how it swings.
#[derive(Debug, Clone)]
pub struct Joint {
    /// Guaranteed `< nodes.len()`.
    pub node: usize,
    /// The bone the tail hangs on (none: virtual tip 0.07m along rest direction). Guaranteed `< nodes.len()` if `Some`.
    pub child: Option<usize>,
    /// Optional center space node. Guaranteed `< nodes.len()` if `Some`.
    pub center: Option<usize>,
    pub hit_radius: f64,
    pub stiffness: f64,
    pub gravity_power: f64,
    pub gravity_dir: V3,
    pub drag_force: f64,
    /// Validated collider indices into `SpringRig::colliders`.
    pub colliders: Vec<usize>,
}

/// Precomputed immutable rest-pose data for one spring joint.
#[derive(Debug, Clone)]
struct JointInit {
    initial_local: Mat4,
    initial_local_inv: Mat4,
    initial_rotation: Quat,
    initial_child: V3,
    axis: V3,
    init_tail: V3,
    /// Non-spring ancestors between nearest spring ancestor and `joint.node` (almost always empty).
    gap_ancestors: Vec<usize>,
    /// True when `joint.child` is a direct child of `joint.node`.
    child_is_direct: bool,
    /// If `joint.child` is a deeper descendant of `joint.node`, intermediate nodes to refresh.
    child_path: Vec<usize>,
}

/// Immutable spring bone definition and precomputed update schedule for a VRM asset.
#[derive(Debug, Clone, Default)]
pub struct SpringRig {
    /// Joints already sorted in parent-before-child depth order.
    pub joints: Vec<Joint>,
    pub colliders: Vec<Collider>,
    initial: Vec<JointInit>,
    /// Whether `colliders[c]` sits on or below a spring joint (almost always false).
    collider_dynamic: Vec<bool>,
    /// Non-spring scene nodes beneath at least one spring joint, in parent-before-child order.
    post_descendants: Vec<usize>,
}

/// Mutable per-instance spring simulation state and reusable scratch buffers.
#[derive(Debug, Clone, Default)]
pub struct SpringState {
    /// `(current, prev)` tail positions in center space, parallel to `SpringRig::joints`.
    tails: Vec<(V3, V3)>,
    /// Cached collider world matrices for the current frame.
    collider_mats: Vec<Mat4>,
    /// Cached `(center_node, center_world_inv)` pairs for the current frame.
    center_invs: Vec<(usize, Mat4)>,
}

impl SpringRig {
    /// Parses VRM 1.0 (`VRMC_springBone`) and 0.x (`secondaryAnimation`) spring definitions,
    /// validating every node and collider index at load time and precomputing the depth-sorted schedule.
    pub(crate) fn load(glb: &Glb, nodes: &[NodeRest], in_scene: &[usize], flip: f64) -> Self {
        let (mut joints, colliders) = read_springs(glb, nodes);
        if joints.is_empty() {
            return Self { joints, colliders, ..Self::default() };
        }

        // Precompute node depth with cycle protection so parents are always updated before children.
        let depth_of = |start: usize| -> usize {
            let (mut depth, mut n) = (0usize, start);
            while let Some(parent) = nodes[n].parent {
                depth += 1;
                if depth > nodes.len() {
                    break;
                }
                n = parent;
            }
            depth
        };
        let mut order: Vec<(usize, usize)> = joints.iter().enumerate().map(|(i, j)| (depth_of(j.node), i)).collect();
        order.sort_by_key(|&(d, i)| (d, i));
        let sorted_joints: Vec<Joint> = order.into_iter().map(|(_, i)| joints[i].clone()).collect();
        joints = sorted_joints;

        let mut is_spring = vec![false; nodes.len()];
        for j in &joints {
            is_spring[j.node] = true;
        }
        let mut under_spring = vec![false; nodes.len()];
        for &n in in_scene {
            if is_spring[n] || nodes[n].parent.is_some_and(|p| under_spring[p]) {
                under_spring[n] = true;
            }
        }
        let post_descendants: Vec<usize> = in_scene
            .iter()
            .copied()
            .filter(|&n| under_spring[n] && !is_spring[n])
            .collect();
        let collider_dynamic: Vec<bool> = colliders.iter().map(|c| under_spring[c.node]).collect();

        let scene0 = if flip < 0.0 {
            Mat4::compose(V3::ZERO, Quat::from_euler(0.0, std::f64::consts::PI, 0.0), V3::new(1.0, 1.0, 1.0))
        } else {
            Mat4::IDENTITY
        };

        let initial: Vec<JointInit> = joints
            .iter()
            .map(|joint| {
                let node = &nodes[joint.node];
                let parent_rest = node.parent.map_or(Mat4::IDENTITY, |p| nodes[p].rest);
                let initial_local = parent_rest.inverse().mul(node.rest);
                let initial_local_inv = initial_local.inverse_affine();
                let initial_child = joint.child.map_or_else(|| node.position.normalized().scale(0.07), |c| nodes[c].position);
                let world_rest = scene0.mul(node.rest);
                let world_tail = initial_child.through(&world_rest);
                let init_tail = match joint.center {
                    Some(c) => world_tail.through(&scene0.mul(nodes[c].rest).inverse()),
                    None => world_tail,
                };

                // Collect any non-spring gap nodes between nearest spring ancestor and this joint.
                let mut gap_ancestors = Vec::new();
                if let Some(p) = node.parent
                    && under_spring[p]
                    && !is_spring[p]
                {
                    let mut cur = Some(p);
                    let mut steps = 0;
                    while let Some(a) = cur {
                        if is_spring[a] || steps > nodes.len() {
                            break;
                        }
                        gap_ancestors.push(a);
                        cur = nodes[a].parent;
                        steps += 1;
                    }
                    gap_ancestors.reverse();
                }

                let child_is_direct = joint.child.is_some_and(|c| nodes[c].parent == Some(joint.node));
                let mut child_path = Vec::new();
                if let Some(c) = joint.child
                    && !child_is_direct
                {
                    let mut cur = Some(c);
                    let mut steps = 0;
                    while let Some(a) = cur {
                        if a == joint.node || steps > nodes.len() {
                            break;
                        }
                        child_path.push(a);
                        cur = nodes[a].parent;
                        steps += 1;
                    }
                    child_path.reverse();
                }

                JointInit {
                    initial_local,
                    initial_local_inv,
                    initial_rotation: initial_local.decompose().1,
                    initial_child,
                    axis: initial_child.normalized(),
                    init_tail,
                    gap_ancestors,
                    child_is_direct,
                    child_path,
                }
            })
            .collect();

        Self { joints, colliders, initial, collider_dynamic, post_descendants }
    }

    /// Creates fresh rest-pose simulation state for this spring rig.
    pub(crate) fn init_state(&self) -> SpringState {
        SpringState {
            tails: self.initial.iter().map(|i| (i.init_tail, i.init_tail)).collect(),
            collider_mats: vec![Mat4::IDENTITY; self.colliders.len()],
            center_invs: Vec::new(),
        }
    }
}

impl SpringState {
    /// Advances spring bones by `dt` seconds in precomputed depth order with O(N) matrix updates.
    pub(crate) fn update(&mut self, rig: &SpringRig, nodes_rest: &[NodeRest], nodes_pose: &mut [NodePose], dt: f64) {
        if dt <= 0.0 || rig.joints.is_empty() {
            return;
        }
        // Compute all static collider matrices once per frame.
        if self.collider_mats.len() != rig.colliders.len() {
            self.collider_mats.resize(rig.colliders.len(), Mat4::IDENTITY);
        }
        for (c, collider) in rig.colliders.iter().enumerate() {
            if !rig.collider_dynamic[c] {
                self.collider_mats[c] = collider_matrix(collider, nodes_pose);
            }
        }
        self.center_invs.clear();

        let mut last_parent: Option<(usize, Mat4)> = None;

        for (i, joint) in rig.joints.iter().enumerate() {
            let init = &rig.initial[i];

            // Refresh any non-spring gap nodes between a parent spring and this joint.
            for &g in &init.gap_ancestors {
                if let Some(p) = nodes_rest[g].parent {
                    nodes_pose[g].world = nodes_pose[p].world.mul(nodes_pose[g].own(nodes_rest[g].scale));
                }
            }

            let parent_idx = nodes_rest[joint.node].parent;
            let parent = match parent_idx {
                Some(p) => {
                    let pw = nodes_pose[p].world;
                    nodes_pose[joint.node].world = pw.mul(nodes_pose[joint.node].own(nodes_rest[joint.node].scale));
                    pw
                }
                None => Mat4::IDENTITY,
            };

            if init.axis.length() <= 1e-6 {
                continue;
            }
            let node_world = nodes_pose[joint.node].world;
            let at = node_world.position();
            let tail_rest = if init.child_is_direct {
                let c = joint.child.expect("direct child");
                nodes_pose[c].position.through(&node_world)
            } else if let Some(c) = joint.child {
                for &n in &init.child_path {
                    if let Some(p) = nodes_rest[n].parent {
                        nodes_pose[n].world = nodes_pose[p].world.mul(nodes_pose[n].own(nodes_rest[n].scale));
                    }
                }
                nodes_pose[c].world.position()
            } else {
                init.initial_child.through(&node_world)
            };
            let length = at.distance(tail_rest);
            if length <= 1e-6 {
                continue;
            }

            let axis = init.axis.direction_through(&init.initial_local).direction_through(&parent).normalized();
            let (current, prev) = self.tails[i];
            let mut next = current + (current - prev).scale(1.0 - joint.drag_force);
            if let Some(c) = joint.center {
                next = next.through(&nodes_pose[c].world);
            }
            next = next + axis.scale(joint.stiffness * dt) + joint.gravity_dir.scale(joint.gravity_power * dt);
            let delta = next - at;
            next = if delta.length() > 1e-9 {
                at + delta.normalized().scale(length)
            } else {
                at + axis.scale(length)
            };

            for &c in &joint.colliders {
                let collider = &rig.colliders[c];
                let mat = if rig.collider_dynamic[c] {
                    let m = collider_matrix(collider, nodes_pose);
                    self.collider_mats[c] = m;
                    &self.collider_mats[c]
                } else {
                    &self.collider_mats[c]
                };
                let (distance, out) = collider.shape.collide(mat, next, joint.hit_radius);
                if distance < 0.0 {
                    next = next + out.scale(-distance);
                    let pushed = next - at;
                    if pushed.length() > 1e-9 {
                        next = at + pushed.normalized().scale(length);
                    }
                }
            }

            let next_in_center = match joint.center {
                Some(c) => {
                    let inv = match self.center_invs.iter().find(|&&(idx, _)| idx == c) {
                        Some(&(_, inv)) => inv,
                        None => {
                            let inv = nodes_pose[c].world.inverse_affine();
                            self.center_invs.push((c, inv));
                            inv
                        }
                    };
                    next.through(&inv)
                }
                None => next,
            };
            self.tails[i] = (next_in_center, current);

            let local_tail = match parent_idx {
                Some(p) => {
                    let parent_inv = match last_parent {
                        Some((lp, inv)) if lp == p => inv,
                        _ => {
                            let inv = parent.inverse_affine();
                            last_parent = Some((p, inv));
                            inv
                        }
                    };
                    next.through(&parent_inv).through(&init.initial_local_inv)
                }
                None => next.through(&init.initial_local_inv),
            };

            if local_tail.length() > 1e-9 {
                nodes_pose[joint.node].quaternion = init.initial_rotation.mul(Quat::from_to(init.axis, local_tail.normalized()));
                nodes_pose[joint.node].world = parent.mul(nodes_pose[joint.node].own(nodes_rest[joint.node].scale));
            }
        }

        // Single top-down pass over all non-spring descendants of spring joints.
        for &n in &rig.post_descendants {
            if let Some(p) = nodes_rest[n].parent {
                nodes_pose[n].world = nodes_pose[p].world.mul(nodes_pose[n].own(nodes_rest[n].scale));
            }
        }
    }
}

/// Where a collider stands: its node's world, with its own offset baked into the translation.
fn collider_matrix(collider: &Collider, nodes: &[NodePose]) -> Mat4 {
    let mut m = nodes[collider.node].world;
    let at = collider.shape.offset().through(&m);
    m.0[12] = at.x();
    m.0[13] = at.y();
    m.0[14] = at.z();
    m
}

fn json_list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[][..], Vec::as_slice)
}

fn valid_node(v: Option<&Value>, count: usize) -> Option<usize> {
    v.and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < count)
}

fn read_shape(shape: Option<&Value>) -> Option<Shape> {
    if let Some(s) = shape.and_then(|s| s.get("sphere")) {
        return Some(Shape::Sphere {
            offset: vector(s.get("offset"), [0.0; 3]),
            radius: s.get("radius").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    if let Some(c) = shape.and_then(|s| s.get("capsule")) {
        return Some(Shape::Capsule {
            offset: vector(c.get("offset"), [0.0; 3]),
            tail: vector(c.get("tail"), [0.0; 3]),
            radius: c.get("radius").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    let p = shape.and_then(|s| s.get("plane"))?;
    Some(Shape::Plane {
        offset: vector(p.get("offset"), [0.0; 3]),
        normal: vector(p.get("normal"), [0.0; 3]),
    })
}

/// Reads VRM 1.0 (`VRMC_springBone`) and 0.x (`secondaryAnimation`) springs, validating every index.
fn read_springs(glb: &Glb, nodes: &[NodeRest]) -> (Vec<Joint>, Vec<Collider>) {
    let count = nodes.len();
    let mut colliders: Vec<Collider> = Vec::new();
    let mut joints: Vec<Joint> = Vec::new();
    let number = |v: Option<&Value>, at: f64| v.and_then(Value::as_f64).unwrap_or(at);

    if let Some(ext) = glb.at("/extensions/VRMC_springBone") {
        // Keep a raw-index remap table so invalid colliders never shift group indices.
        let mut remap: Vec<Option<usize>> = Vec::new();
        for def in json_list(ext.get("colliders")) {
            let entry = valid_node(def.get("node"), count)
                .and_then(|node| read_shape(def.get("shape")).map(|shape| (node, shape)))
                .map(|(node, shape)| {
                    let idx = colliders.len();
                    colliders.push(Collider { node, shape });
                    idx
                });
            remap.push(entry);
        }
        let groups: Vec<Vec<usize>> = json_list(ext.get("colliderGroups"))
            .iter()
            .map(|g| {
                json_list(g.get("colliders"))
                    .iter()
                    .filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok()))
                    .filter_map(|i| remap.get(i).copied().flatten())
                    .collect()
            })
            .collect();
        for spring in json_list(ext.get("springs")) {
            let center = valid_node(spring.get("center"), count);
            let mut used: Vec<usize> = Vec::new();
            for i in json_list(spring.get("colliderGroups")).iter().filter_map(Value::as_u64) {
                if let Some(group) = usize::try_from(i).ok().and_then(|idx| groups.get(idx)) {
                    used.extend(group.iter().copied());
                }
            }
            let defs = json_list(spring.get("joints"));
            for pair in defs.windows(2) {
                let Some(node) = valid_node(pair[0].get("node"), count) else { continue };
                let child = valid_node(pair[1].get("node"), count);
                joints.push(Joint {
                    node,
                    child,
                    center,
                    hit_radius: number(pair[0].get("hitRadius"), 0.0),
                    stiffness: number(pair[0].get("stiffness"), 1.0),
                    gravity_power: number(pair[0].get("gravityPower"), 0.0),
                    gravity_dir: vector(pair[0].get("gravityDir"), [0.0, -1.0, 0.0]),
                    drag_force: number(pair[0].get("dragForce"), 0.4),
                    colliders: used.clone(),
                });
            }
        }
    }

    if let Some(ext) = glb.at("/extensions/VRM/secondaryAnimation") {
        let groups: Vec<Vec<usize>> = json_list(ext.get("colliderGroups"))
            .iter()
            .map(|g| {
                let Some(node) = valid_node(g.get("node"), count) else {
                    return Vec::new();
                };
                let first = colliders.len();
                for c in json_list(g.get("colliders")) {
                    let offset = vector(c.get("offset"), [0.0; 3]);
                    // 0.x's z is flipped relative to 1.0.
                    colliders.push(Collider {
                        node,
                        shape: Shape::Sphere {
                            offset: V3::new(offset.x(), offset.y(), -offset.z()),
                            radius: number(c.get("radius"), 0.0),
                        },
                    });
                }
                (first..colliders.len()).collect()
            })
            .collect();
        for group in json_list(ext.get("boneGroups")) {
            let center = valid_node(group.get("center"), count);
            let mut used: Vec<usize> = Vec::new();
            for i in json_list(group.get("colliderGroups")).iter().filter_map(Value::as_u64) {
                if let Some(group) = usize::try_from(i).ok().and_then(|idx| groups.get(idx)) {
                    used.extend(group.iter().copied());
                }
            }
            let (hit_radius, stiffness, gravity_power, gravity_dir, drag_force) = (
                number(group.get("hitRadius"), 0.0),
                number(group.get("stiffiness"), 1.0),
                number(group.get("gravityPower"), 0.0),
                vector(group.get("gravityDir"), [0.0, -1.0, 0.0]),
                number(group.get("dragForce"), 0.4),
            );
            for root in json_list(group.get("bones")) {
                let Some(root_idx) = valid_node(Some(root), count) else { continue };
                let mut visited = HashSet::new();
                let mut stack = vec![root_idx];
                while let Some(n) = stack.pop() {
                    if !visited.insert(n) {
                        continue;
                    }
                    let node = &nodes[n];
                    joints.push(Joint {
                        node: n,
                        child: node.children.first().copied(),
                        center,
                        hit_radius,
                        stiffness,
                        gravity_power,
                        gravity_dir,
                        drag_force,
                        colliders: used.clone(),
                    });
                    stack.extend(node.children.iter().copied());
                }
            }
        }
    }

    (joints, colliders)
}
