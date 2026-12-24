import onnx
from onnx import helper as h, TensorProto as T
v=h.make_tensor('test',T.FLOAT,[1,384],[1]+[0]*383)
graph=h.make_graph([h.make_node('Constant',[],['features'],value=v)],'constant',
    [h.make_tensor_value_info('pixels',T.FLOAT,[1,3,224,224])],[h.make_tensor_value_info('features',T.FLOAT,[1,384])])
model=h.make_model(graph,opset_imports=[h.make_opsetid('',15)],ir_version=9)
onnx.checker.check_model(model)
onnx.save(model,'qa/encoder.onnx')
