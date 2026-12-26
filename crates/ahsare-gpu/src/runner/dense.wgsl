// Row-major C[M,N] = A[M,K] @ B[K,N]. Partial tiles are zero padded.
// All lanes visit both barriers, including out-of-bounds lanes.
struct Shape {
    rows: u32,
    inner: u32,
    cols: u32,
    pad: u32,
}
@group(0) @binding(0) var<storage, read> a: array<f32>;
@group(0) @binding(1) var<storage, read> b: array<f32>;
@group(0) @binding(2) var<storage, read_write> c: array<f32>;
@group(0) @binding(3) var<uniform> shape: Shape;
var<workgroup> left_tile: array<array<f32, 8>, 8>;
var<workgroup> right_tile: array<array<f32, 8>, 8>;

@compute @workgroup_size(8, 8)
fn mm(@builtin(global_invocation_id) id: vec3<u32>,
      @builtin(local_invocation_id) lane: vec3<u32>) {
    var sum = 0.0;
    for (var base = 0u; base < shape.inner; base += 8u) {
        var x = 0.0;
        var y = 0.0;
        if id.y < shape.rows && base + lane.x < shape.inner {
            x = a[id.y * shape.inner + base + lane.x];
        }
        if id.x < shape.cols && base + lane.y < shape.inner {
            y = b[(base + lane.y) * shape.cols + id.x];
        }
        left_tile[lane.y][lane.x] = x;
        right_tile[lane.y][lane.x] = y;
        workgroupBarrier();
        for (var k = 0u; k < 8u; k++) {
            sum += left_tile[lane.y][k] * right_tile[k][lane.x];
        }
        workgroupBarrier();
    }
    if id.y < shape.rows && id.x < shape.cols {
        c[id.y * shape.cols + id.x] = sum;
    }
}
