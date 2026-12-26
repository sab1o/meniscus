// The mouse pointer over a picture of the screen, pixel for pixel. `dev/shaders.ps1` compiles it.
Texture2D<float4> behind : register(t0); // What the screen has in the box that is drawn.
Texture2D<float4> shape : register(t1);  // Left half: what lies over it. Right half: which of its bits turn over.
cbuffer Place : register(b0) {
    int2 box; // Of the drawn box and of the pointer, on the screen.
    int2 at;
    int wide; // Of the pointer.
};

float4 vertex(uint n : SV_VertexID) : SV_Position {
    return float4(n == 1 ? 3 : -1, n == 2 ? -3 : 1, 0, 1);
}

float4 pixel(float4 p : SV_Position) : SV_Target {
    int2 on = int2(p.xy);
    float4 was = behind.Load(int3(on - box, 0));
    float4 over = shape.Load(int3(on - at, 0));
    uint3 bits = uint3(round(shape.Load(int3(on - at + int2(wide, 0), 0)).rgb * 255));
    uint3 now = uint3(round(lerp(was.rgb, over.rgb, over.a) * 255));
    return float4((now ^ bits) / 255.0, was.a);
}
